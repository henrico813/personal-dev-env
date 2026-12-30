//! Finds the hub's own faults and keeps them in `faults.json`.
//! The wake scan adds its own in `wake-faults.json`. Read
//! `save_found_faults` first, then `read_fresh_faults`, which the
//! board reads. The file holds one object, such as
//! `{"written_at": "2026-12-14T18:30:00Z", "faults": [...]}`, with
//! each fault as `SavedFault` shows.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use jiff::{SignedDuration, Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use super::WatchedRun;
use crate::external::herdr::{Agent, AgentStatus};
use crate::sessions::closing;
use crate::shared::run_folder::write_file_whole;
use crate::shared::{HubError, Tools};

/// The folder in the state folder that holds the file, beside
/// `wait-notices.json`.
const FOLDER: &str = "hub";
const FILE_NAME: &str = "faults.json";

/// How old the file may be and still count. The watcher writes it once
/// a minute, so an older file means the watcher stopped.
const FRESH_FOR: SignedDuration = SignedDuration::from_mins(3);

/// The file of the wakeups no hub could take, which each scan of
/// `hub watch wake` writes whole in the shape of `faults.json`.
const WAKE_FILE_NAME: &str = "wake-faults.json";

/// How old the wake scan's file may be and still count. A scan's board
/// read can take minutes, and the watch kills a scan at 10 minutes, so
/// the limit leaves time for the next scan to start and write.
const WAKE_FRESH_FOR: SignedDuration = SignedDuration::from_mins(15);

/// What `faults.json` holds.
#[derive(Debug, Serialize, Deserialize)]
struct FaultFile {
    /// When the file was written.
    written_at: Timestamp,
    faults: Vec<SavedFault>,
}

/// One fault the watcher found.
#[derive(Debug, Serialize, Deserialize)]
pub struct SavedFault {
    /// Such as `fault:not-listening:kanban-hub-1`.
    pub id: String,
    pub text: String,
    /// The session the fault names, when it names one.
    pub session: Option<String>,
    /// When the watcher first found the fault.
    pub since: Timestamp,
}

/// Finds the faults and writes `faults.json` whole, even with no
/// fault, so the file's age tells the board the watcher runs. The
/// watcher runs this once a minute. A fault found again keeps the
/// `since` of the last file. Returns a line for each part that could
/// not be read, such as a run's log.
///
/// # Errors
///
/// Fails when Herdr cannot list its agents, the runs folder cannot be
/// read, or the file cannot be written.
pub fn save_found_faults(
    tools: &Tools<'_>,
    runs_folder: &Path,
    now: &Zoned,
) -> Result<Vec<String>, HubError> {
    let path = tools.state_folder.join(FOLDER).join(FILE_NAME);
    let mut failures = Vec::new();
    let mut faults = find_faults(tools, runs_folder, now, &mut failures)?;
    // Only the wake scan reads the board, so it finds the no-hub faults.
    let wake_path = tools.state_folder.join(FOLDER).join(WAKE_FILE_NAME);
    match read_fault_file(&wake_path) {
        Ok(Some(wake)) if now.timestamp().duration_since(wake.written_at) <= WAKE_FRESH_FOR => {
            faults.extend(wake.faults);
        }
        Ok(_) => {}
        Err(error) => failures.push(format!("wake faults: {error}")),
    }
    // A damaged file counts as none. A pass that stopped on it would
    // never write again, and the board would show a stopped watcher.
    let last_faults = match read_fault_file(&path) {
        Ok(Some(last)) => last.faults,
        Ok(None) | Err(_) => Vec::new(),
    };
    for fault in &mut faults {
        let found_before = last_faults.iter().find(|last| last.id == fault.id);
        if let Some(last) = found_before {
            fault.since = last.since;
        }
    }
    let file = FaultFile {
        written_at: now.timestamp(),
        faults,
    };
    write_fault_file(&path, &file)?;
    Ok(failures)
}

/// Returns the faults the watcher can see now, each with `since` set
/// to `now`. A run that cannot be read adds a line to `failures`, and
/// the other runs are still checked.
///
/// # Errors
///
/// Fails when Herdr cannot list its agents or the runs folder cannot
/// be read.
pub fn find_faults(
    tools: &Tools<'_>,
    runs_folder: &Path,
    now: &Zoned,
    failures: &mut Vec<String>,
) -> Result<Vec<SavedFault>, HubError> {
    // The watch cannot read another machine's files, so it leaves that
    // machine's sessions to its own watch.
    let agents: Vec<Agent> = tools
        .herdr
        .list_agents()?
        .into_iter()
        .filter(|agent| agent.machine.is_none())
        .collect();
    let runs = super::find_watched_runs(runs_folder, &agents, failures)?;
    let mut faults = Vec::new();
    for watched in &runs {
        let Some(hub) = &watched.hub else {
            continue;
        };
        // Each run numbers its hubs from 1, so an ended run can name the
        // hub that a newer run has now, and its old unread reports would
        // raise a false fault.
        let belongs_to_newer_run = runs
            .iter()
            .any(|other| super::names_hub_later(other, watched));
        if belongs_to_newer_run {
            continue;
        }
        match find_not_listening_fault(watched, hub, now) {
            Ok(fault) => faults.extend(fault),
            Err(error) => failures.push(super::describe_run_failure(&watched.run, &error)),
        }
    }
    match find_orphans_fault(tools, &agents, now, failures) {
        Ok(fault) => faults.extend(fault),
        Err(error) => failures.push(format!("tabs of ended runs: {error}")),
    }
    Ok(faults)
}

/// Returns the fault of a hub that stopped reading its run's reports,
/// such as `kanban-hub-1 is not listening, 2 reports unread`. Finds
/// one only when the hub's pane is not at work, no `hub next` holds
/// the run's lock, and a report has been unread 10 minutes.
fn find_not_listening_fault(
    watched: &WatchedRun,
    hub: &Agent,
    now: &Zoned,
) -> Result<Option<SavedFault>, HubError> {
    // An unknown status counts as working, since a false fault is
    // worse than a late one.
    let hub_is_busy = matches!(hub.status, AgentStatus::Working | AgentStatus::Unknown);
    let no_next_runs = !watched.run.is_watcher_running()?;
    let announced = &watched.memory.announced;
    let unread: Vec<_> = watched
        .run
        .list_reports(now)?
        .into_iter()
        .filter(|report| announced.get(&report.name) != Some(&report.mtime_ns))
        .collect();
    let has_late_report = unread
        .iter()
        .any(|report| report.age >= super::MISSED_AFTER);
    let hub_stopped_listening = !hub_is_busy && no_next_runs && has_late_report;
    if !hub_stopped_listening {
        return Ok(None);
    }
    let count = unread.len();
    let noun = if count == 1 { "report" } else { "reports" };
    Ok(Some(SavedFault {
        id: format!("fault:not-listening:{}", hub.name),
        text: format!("{} is not listening, {count} {noun} unread", hub.name),
        session: Some(hub.name.clone()),
        since: now.timestamp(),
    }))
}

/// Returns the fault that counts the tabs left open by runs whose hub
/// is gone, such as `40 tabs belong to no live hub`, or `None` when no
/// such tab is open. `hub clean --orphans` reads the same list, so the
/// count falls as it closes them. A run whose log cannot be read adds
/// its line to `failures` once, since `find_watched_runs` may have
/// added the same line.
fn find_orphans_fault(
    tools: &Tools<'_>,
    agents: &[Agent],
    now: &Zoned,
    failures: &mut Vec<String>,
) -> Result<Option<SavedFault>, HubError> {
    let mut skipped = Vec::new();
    let ended_runs = closing::list_orphan_sessions(tools, agents, &mut skipped)?;
    for line in skipped {
        if !failures.contains(&line) {
            failures.push(line);
        }
    }
    let names: BTreeSet<&String> = ended_runs.iter().flat_map(|(_, names)| names).collect();
    // `hub clean --orphans` keeps a tab that another session shares,
    // so the fault leaves that tab out too.
    let kept_tabs: BTreeSet<&str> = agents
        .iter()
        .filter(|agent| !names.contains(&agent.name))
        .map(|agent| agent.tab_id.as_str())
        .collect();
    let tabs: BTreeSet<&str> = agents
        .iter()
        .filter(|agent| names.contains(&agent.name))
        .map(|agent| agent.tab_id.as_str())
        .filter(|tab| !kept_tabs.contains(tab))
        .collect();
    if tabs.is_empty() {
        return Ok(None);
    }
    let count = tabs.len();
    let noun = if count == 1 {
        "tab belongs"
    } else {
        "tabs belong"
    };
    Ok(Some(SavedFault {
        id: "fault:orphans".to_owned(),
        text: format!("{count} {noun} to no live hub"),
        session: None,
        since: now.timestamp(),
    }))
}

/// Returns the faults of the saved file, or `None` when there is no
/// file or the watcher wrote it more than 3 minutes before `now`.
///
/// # Errors
///
/// `HubError::File` when the file cannot be read or parsed.
pub(crate) fn read_fresh_faults(
    state_folder: &Path,
    now: Timestamp,
) -> Result<Option<Vec<SavedFault>>, HubError> {
    let path = state_folder.join(FOLDER).join(FILE_NAME);
    let Some(file) = read_fault_file(&path)? else {
        return Ok(None);
    };
    let age = now.duration_since(file.written_at);
    let is_fresh = age <= FRESH_FOR;
    Ok(is_fresh.then_some(file.faults))
}

/// Writes the wake scan's file whole with a `fault:no-hub:<card>` for
/// each card in `unowned`, which maps a card to what no hub took, such
/// as `PR #336 fails`.
///
/// # Errors
///
/// `HubError::File` when the file cannot be written.
pub(crate) fn save_no_hub_faults(
    state_folder: &Path,
    unowned: &BTreeMap<String, String>,
    now: Timestamp,
) -> Result<(), HubError> {
    let faults = unowned
        .iter()
        .map(|(card, what)| SavedFault {
            id: format!("fault:no-hub:{card}"),
            text: format!("{card} {what}, no hub to fix it"),
            session: None,
            since: now,
        })
        .collect();
    let file = FaultFile {
        written_at: now,
        faults,
    };
    write_fault_file(&state_folder.join(FOLDER).join(WAKE_FILE_NAME), &file)
}

/// Returns the saved file, or `None` when there is none yet.
fn read_fault_file(path: &Path) -> Result<Option<FaultFile>, HubError> {
    let to_file_error = |source: io::Error| HubError::File {
        path: path.to_owned(),
        source,
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(to_file_error(error)),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| to_file_error(error.into()))
}

fn write_fault_file(path: &Path, file: &FaultFile) -> Result<(), HubError> {
    let text = serde_json::to_string(file).map_err(|error| HubError::File {
        path: path.to_owned(),
        source: error.into(),
    })?;
    write_file_whole(path, &text)
}
