//! Finds each wakeup and hands it to the run that owns it. A wakeup
//! is a change a hub session hears of without asking, handed once.
//! `hub watch wake` runs one scan with `run_watch_wake`, the function
//! to read first, and the watch starts that command each minute with
//! `start_scan_when_idle`, so a slow board read never holds up the
//! watch's checks.
//!
//! Each kind of wakeup, such as a failed check, is a `WakeupSource` in
//! `SOURCES`, and `pass_on_wakeups` hands what each finds.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant};

use jiff::{SignedDuration, Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use super::{background, find_watched_runs, jobs, names_hub_later};
use crate::board::Hubs;
use crate::board::card_state::Readiness;
use crate::board::pull_request_list::{CheckResult, read_fetch_time};
use crate::board::queue::{BoardReading, CardLine, read_board_reading};
use crate::external::cards::{CardKey, Stage};
use crate::external::git::MergeTreeState;
use crate::external::herdr::Agent;
use crate::shared::events::{self, AddedWorker, Event, EventKind};
use crate::shared::run_folder::{RunFolder, try_take_file_lock, write_file_whole};
use crate::shared::wakeups::{CHECK_FAILED_PREFIX, REBASE_NEEDED_PREFIX, Wakeup};
use crate::shared::{HubError, Outcome, Tools};

/// The folder of `wakeups.json` in the state folder.
const FOLDER: &str = "hub";
const FILE_NAME: &str = "wakeups.json";
/// The lock one scan holds, beside `wakeups.json`.
const LOCK_FILE_NAME: &str = "wakeups.lock";

/// The least time from one scan's start to the next. The next scan
/// also waits for the last one to end.
const SCAN_EVERY: Duration = Duration::from_secs(60);

/// How long a scan may run before the watch kills it. A board read
/// takes over a minute on a large board, so this is far above it.
const SCAN_LIMIT: Duration = Duration::from_secs(10 * 60);

/// How long the file keeps a finished request that no open run could
/// take, and the ID of each handed finished request and freed slot. No
/// scan reads those IDs; they are a record of what was handed. A
/// failing pull request's entry stays as long as it fails. A needed
/// rebase's entry stays while its card needs it, and a handed one this
/// long after the last read that needed it.
const KEPT_FOR: SignedDuration = SignedDuration::from_hours(7 * 24);

/// How old the `prs` list may be for its failing checks to count. The
/// job `prs` refreshes it every 10 minutes, so an older list means the
/// job stopped, and it may name failures that were fixed since.
const LIST_FRESH_FOR: SignedDuration = SignedDuration::from_mins(30);

/// The start of the board read's problem line that means cards or
/// their notes are missing. Such a read would make a failing pull
/// request look fixed and every ready card look new.
const CARDS_PROBLEM: &str = "cards:";

/// One run whose log names a hub, with what tells whether it owns a
/// session. A run that is not open still owns its sessions, as in the
/// watch, but is handed nothing until it is open again.
struct ScannedRun {
    run: RunFolder,
    /// Every hub the run named, with when, in log order.
    hubs: Vec<(String, Timestamp)>,
    workers: BTreeMap<String, AddedWorker>,
    /// The workers a successor replaced, with when each was added.
    replaced: BTreeMap<String, AddedWorker>,
    /// The folders of the auto runs this run's hub adopted. The hub of
    /// such a run has ended or soon will, so this run gets its lines.
    adopted: Vec<PathBuf>,
    /// Herdr lists the hub and no newer run names it, so `hub next`
    /// reads this run's log.
    is_open: bool,
}

/// The scan the watch started last.
pub(super) struct StartedScan {
    child: Child,
    started: Instant,
}

/// What `wakeups.json` holds between two scans. A key the file lacks
/// reads as empty, so a newer `hub` can add one.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct WakeupFile {
    wakeups: Vec<HandedWakeup>,
    pending_requests: Vec<PendingRequest>,
    /// `None` until a read gives the slot counts.
    capacity: Option<SeenCapacity>,
}

/// One wakeup a run was handed, or a needed rebase saved for a later
/// hub, by the ID `Wakeup::make_id` gives, such as
/// `{"id": "pr-check-failed:demo/app#498", "at": "2026-12-14T18:30:00Z"}`.
/// A handed rebase's `at` is the last read that still needed it.
#[derive(Debug, Serialize, Deserialize)]
struct HandedWakeup {
    id: String,
    at: Timestamp,
    /// Set when a needed rebase was saved because no run could take
    /// it, such as `"no_hub_since": "2026-12-14T18:30:00Z"`. Only a
    /// rebase sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    no_hub_since: Option<Timestamp>,
}

/// A request a scan saw pending and has not handed as finished.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct PendingRequest {
    id: String,
    /// Who filed it, kept after that session ends so its run still
    /// hears how the request finished.
    session: Option<String>,
    /// When a scan first saw it pending. Session names repeat between
    /// runs, so only a run that had the session by then owns it.
    seen: Timestamp,
    /// The folder of the run that owned the filer at `seen`. It
    /// outlives a restart of that run's watch and a handoff, which
    /// both move the time the run named its hub.
    run: Option<PathBuf>,
}

/// The worker slots and ready cards of the last read.
#[derive(Debug, Serialize, Deserialize)]
struct SeenCapacity {
    /// Every active slot was taken.
    full: bool,
    /// The todo cards that could start.
    ready: Vec<CardKey>,
}

impl WakeupFile {
    /// Records `id` as handed at `at`, in place of an older entry.
    fn record_handed(&mut self, id: String, at: Timestamp) {
        self.wakeups.retain(|entry| entry.id != id);
        self.wakeups.push(HandedWakeup {
            id,
            at,
            no_hub_since: None,
        });
    }
}

/// What one scan read in full.
struct ScanReads {
    /// Every run's log was read, so the run that owns each session is
    /// known.
    has_every_log: bool,
    /// The `prs` list was saved less than `LIST_FRESH_FOR` ago.
    has_fresh_list: bool,
    /// The board read gave every card and its notes.
    has_every_card: bool,
}

/// What every source reads in one scan.
struct Scan<'s> {
    tools: &'s Tools<'s>,
    reading: &'s BoardReading,
    runs: &'s [ScannedRun],
    now: Timestamp,
    reads: ScanReads,
}

/// A wakeup a source found, with the runs whose `hub next` prints it.
struct FoundWakeup<'s> {
    wakeup: Wakeup,
    /// Empty while no open run takes it, and the scan then neither
    /// records nor hands it.
    runs: Vec<&'s ScannedRun>,
}

/// One kind of wakeup a scan finds, such as a failed check. To add a
/// kind, implement this for a new type and add it to `SOURCES`.
trait WakeupSource {
    /// Tells whether `reads` are full enough to trust what this source
    /// finds.
    fn can_trust(&self, reads: &ScanReads) -> bool;

    /// Returns this kind's new wakeups and updates its part of `file`,
    /// such as the requests that wait.
    ///
    /// # Errors
    ///
    /// `HubError::File` when a file the source reads cannot be read.
    fn find_wakeups<'s>(
        &self,
        scan: &Scan<'s>,
        file: &mut WakeupFile,
    ) -> Result<Vec<FoundWakeup<'s>>, HubError>;

    /// Tells whether the saved entry `id` stays past `KEPT_FOR`, which
    /// only a source that drops its own entries wants.
    fn is_kept_past_age(&self, _id: &str) -> bool {
        false
    }
}

/// Every kind of wakeup, in the order a scan hands them.
const SOURCES: &[&dyn WakeupSource] =
    &[&FinishedRequests, &FailedChecks, &FreedSlot, &NeededRebases];

/// Starts `program watch wake` in the background once the scan in
/// `scan` has ended and `SCAN_EVERY` has passed since it started, with
/// `now` as the time. It kills the process group of a scan older than
/// `SCAN_LIMIT`, and empties `log` before each start. Returns a line
/// for the watch's log when it killed a scan or could not start one.
pub(super) fn start_scan_when_idle(
    program: &Path,
    log: &Path,
    scan: &mut Option<StartedScan>,
    now: Instant,
) -> Option<String> {
    if let Some(last) = scan {
        let age = now.duration_since(last.started);
        if age < SCAN_EVERY {
            return None;
        }
        // A child that cannot be asked counts as ended.
        let is_running = matches!(last.child.try_wait(), Ok(None));
        let is_past_limit = age >= SCAN_LIMIT;
        if is_running && !is_past_limit {
            return None;
        }
        if is_running {
            // The group holds what the scan started, such as a `card`
            // hung on the network drive. A later check reaps the scan,
            // so one that does not die never holds up a check.
            jobs::send_signal_to_group(last.child.id(), "KILL");
            let _ = last.child.kill();
            let minutes = SCAN_LIMIT.as_secs() / 60;
            return Some(format!("wake scan killed after {minutes} minutes"));
        }
    }
    let args = [OsString::from("watch"), OsString::from("wake")];
    // Emptied first, so a failure that lasts adds no line each minute.
    let started =
        fs::write(log, "").and_then(|()| background::start_in_background(program, &args, log));
    match started {
        Ok(child) => {
            *scan = Some(StartedScan {
                child,
                started: now,
            });
            None
        }
        Err(error) => {
            *scan = None;
            Some(format!("wake scan not started: {error}"))
        }
    }
}

/// Runs one scan, for `hub watch wake`, and returns the line
/// `a scan already runs` when another scan holds the lock. A Herdr or
/// board failure goes to `log` and ends the scan with no error, since
/// the next scan finds the same changes. A run whose log cannot be read
/// goes to `log` too.
///
/// # Errors
///
/// `HubError::File` when `wakeups.json`, its lock, the run folders or
/// the request folder cannot be read or written, or a run's log cannot
/// be written. After a run's failure every other run is still served.
pub fn run_watch_wake(
    tools: &Tools<'_>,
    runs_folder: &Path,
    now: &Zoned,
    log: &mut dyn Write,
) -> Result<Outcome, HubError> {
    let folder = tools.state_folder.join(FOLDER);
    fs::create_dir_all(&folder).map_err(|source| HubError::File {
        path: folder.clone(),
        source,
    })?;
    // A scan run by hand beside the watch's could read the file before
    // the other wrote it, and both would hand one change.
    let Some(_lock) = try_take_file_lock(&folder.join(LOCK_FILE_NAME))? else {
        return Ok(Outcome::from_line("a scan already runs".to_owned()));
    };
    let agents = match tools.herdr.list_agents() {
        Ok(agents) => agents,
        Err(error) => return Ok(finish_scan_without_read(log, &error.into())),
    };
    let mut unread = Vec::new();
    let runs = read_scanned_runs(runs_folder, &agents, &mut unread)?;
    for run in &unread {
        // A failed write to the log must not stop the scan.
        let _ = writeln!(
            log,
            "hub watch wake: checks, requests and rebases wait for {run}"
        );
    }
    // No hub would read a wakeup, so the slow board read is left out.
    if !runs.iter().any(|run| run.is_open) {
        return Ok(Outcome { lines: Vec::new() });
    }
    // Read before the board, so the list the board read loads is at
    // least this fresh.
    let fetched = read_fetch_time(tools.pr_list);
    let hubs = Hubs::Live(runs_folder.to_owned());
    let reading = match read_board_reading(tools, &hubs, now.time_zone()) {
        Ok(reading) => reading,
        Err(error) => return Ok(finish_scan_without_read(log, &error)),
    };
    let at = now.timestamp();
    let has_fresh_list = fetched.is_some_and(|fetched| at.duration_since(fetched) < LIST_FRESH_FOR);
    let has_every_card = !reading
        .problems
        .iter()
        .any(|problem| problem.starts_with(CARDS_PROBLEM));
    let reads = ScanReads {
        has_every_log: unread.is_empty(),
        has_fresh_list,
        has_every_card,
    };
    let scan = Scan {
        tools,
        reading: &reading,
        runs: &runs,
        now: at,
        reads,
    };
    let mut failures = Vec::new();
    pass_on_wakeups(&scan, &mut failures)?;
    let mut failures = failures.into_iter();
    let Some(first_failure) = failures.next() else {
        return Ok(Outcome { lines: Vec::new() });
    };
    for failure in failures {
        // A failed write to the log must not hide the first failure.
        let _ = writeln!(log, "hub watch wake: {failure}");
    }
    Err(first_failure)
}

/// Writes to `log` why this scan handed nothing, and ends it.
fn finish_scan_without_read(log: &mut dyn Write, error: &HubError) -> Outcome {
    // A failed write to the log must not turn a lost scan into an error.
    let _ = writeln!(log, "hub watch wake: {error}");
    Outcome { lines: Vec::new() }
}

/// Asks each source in `SOURCES` that can trust this scan's reads for
/// its wakeups, records the ones a run takes in `wakeups.json`, then
/// appends each to its runs' logs as a `wakeup_handed` event.
///
/// # Errors
///
/// `HubError::File` when the file cannot be read or written, or a file
/// a source reads cannot be read. Nothing is handed then.
fn pass_on_wakeups(scan: &Scan<'_>, failures: &mut Vec<HubError>) -> Result<(), HubError> {
    let path = scan.tools.state_folder.join(FOLDER).join(FILE_NAME);
    let mut file = read_wakeup_file(&path)?.unwrap_or_default();
    let mut found = Vec::new();
    for source in SOURCES {
        // A source left out keeps its saved state for a later scan.
        if source.can_trust(&scan.reads) {
            found.extend(source.find_wakeups(scan, &mut file)?);
        }
    }
    let handed = keep_first_taken_of_each_id(found);
    let now = scan.now;
    file.wakeups.retain(|entry| {
        let is_kept_by_source = SOURCES
            .iter()
            .any(|source| source.is_kept_past_age(&entry.id));
        let is_recent = now.duration_since(entry.at) < KEPT_FOR;
        is_kept_by_source || is_recent
    });
    for found in &handed {
        file.record_handed(found.wakeup.make_id(), now);
    }
    // Recorded before any is handed, so a failed append loses a line
    // and never prints one twice.
    write_wakeup_file(&path, &file)?;
    for found in handed {
        let id = found.wakeup.make_id();
        for run in found.runs {
            let kind = EventKind::WakeupHanded {
                id: id.clone(),
                wakeup: found.wakeup.clone(),
            };
            let appended = events::append_event(&run.run, &Event { at: now, kind });
            // The other runs still get their wakeups.
            failures.extend(appended.err());
        }
    }
    Ok(())
}

/// Keeps the first found wakeup of each ID that a run takes. A pull
/// request that two cards link is found twice and handed once.
fn keep_first_taken_of_each_id(found: Vec<FoundWakeup<'_>>) -> Vec<FoundWakeup<'_>> {
    let mut ids = BTreeSet::new();
    let is_first_taken = |found: &FoundWakeup<'_>| {
        let is_taken = !found.runs.is_empty();
        // Taken is checked first, so a wakeup no run takes leaves its
        // ID to another card's.
        is_taken && ids.insert(found.wakeup.make_id())
    };
    found.into_iter().filter(is_first_taken).collect()
}

/// For each run in `runs_folder` whose log names a hub, reads its hubs,
/// its workers and whether it is open. A run whose log cannot be read
/// is left out, and `unread` gets its folder and error.
fn read_scanned_runs(
    runs_folder: &Path,
    agents: &[Agent],
    unread: &mut Vec<String>,
) -> Result<Vec<ScannedRun>, HubError> {
    let watched = find_watched_runs(runs_folder, agents, unread)?;
    // An ended run can name the hub a newer run has now, and no
    // `hub next` reads the ended run's log.
    let is_open: Vec<bool> = watched
        .iter()
        .map(|run| {
            let is_listed = run.hub.is_some();
            let is_newest = !watched.iter().any(|other| names_hub_later(other, run));
            is_listed && is_newest
        })
        .collect();
    let runs = watched
        .into_iter()
        .zip(is_open)
        .map(|(watched, is_open)| ScannedRun {
            run: watched.run,
            hubs: watched.watch.hubs,
            workers: watched.memory.workers,
            replaced: watched.memory.replaced_workers,
            adopted: watched.memory.auto_runs.into_values().collect(),
            is_open,
        });
    Ok(runs.collect())
}

/// Returns the saved file, or `None` when there is none yet.
fn read_wakeup_file(path: &Path) -> Result<Option<WakeupFile>, HubError> {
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

fn write_wakeup_file(path: &Path, file: &WakeupFile) -> Result<(), HubError> {
    let to_file_error = |source: io::Error| HubError::File {
        path: path.to_owned(),
        source,
    };
    let text = serde_json::to_string(file).map_err(|error| to_file_error(error.into()))?;
    write_file_whole(path, &text)
}

/// Returns the run that owned one of `sessions` at `seen`, open or not.
/// The run that named it as its hub last by then wins, also after a
/// handoff. Else the run that added it as a worker last by then wins,
/// also after a successor replaced it.
fn find_owning_run<'a>(
    runs: &'a [ScannedRun],
    sessions: &[String],
    seen: Timestamp,
) -> Option<&'a ScannedRun> {
    let find_hub_claim = |run: &ScannedRun| {
        let claims = run.hubs.iter().filter(|(hub, _)| sessions.contains(hub));
        claims.map(|(_, at)| *at).filter(|at| *at <= seen).max()
    };
    let find_worker_claim = |run: &ScannedRun| {
        let claims = sessions.iter().filter_map(|name| run.workers.get(name));
        let replaced = sessions.iter().filter_map(|name| run.replaced.get(name));
        let claims = claims.chain(replaced);
        claims.map(|added| added.at).filter(|at| *at <= seen).max()
    };
    find_latest_claim(runs, find_hub_claim).or_else(|| find_latest_claim(runs, find_worker_claim))
}

/// Returns the run of `runs` whose claim, as `find_claim` gives it, is
/// the latest.
fn find_latest_claim(
    runs: &[ScannedRun],
    find_claim: impl Fn(&ScannedRun) -> Option<Timestamp>,
) -> Option<&ScannedRun> {
    let claims = runs
        .iter()
        .filter_map(|run| find_claim(run).map(|at| (at, run)));
    claims.max_by_key(|(at, _)| *at).map(|(_, run)| run)
}

/// Returns the run whose `hub next` gets the lines `owner` owns, while
/// that run is open. That is a run that adopted `owner`, an open one
/// first, else `owner`.
fn find_reading_run<'a>(runs: &'a [ScannedRun], owner: &'a ScannedRun) -> Option<&'a ScannedRun> {
    let has_adopted = |run: &&ScannedRun| run.adopted.iter().any(|path| path == owner.run.path());
    // Two runs can name one adopted run, and only an open one prints.
    let open_adopter = runs.iter().filter(|run| run.is_open).find(has_adopted);
    let adopter = open_adopter.or_else(|| runs.iter().find(has_adopted));
    Some(adopter.unwrap_or(owner)).filter(|run| run.is_open)
}

/// Pull requests a card links whose checks fail now and that no scan
/// has handed since they last turned to fails, each for the run that
/// gets the card's worker's lines. The file keeps a failing pull
/// request's entry until a read no longer lists it as failing, so a
/// second failure after a fix is handed again.
struct FailedChecks;

impl WakeupSource for FailedChecks {
    // An old list hands no failure and clears none. An unread log may
    // own the card's worker, and another run would get the line.
    fn can_trust(&self, reads: &ScanReads) -> bool {
        reads.has_every_card && reads.has_fresh_list && reads.has_every_log
    }

    fn find_wakeups<'s>(
        &self,
        scan: &Scan<'s>,
        file: &mut WakeupFile,
    ) -> Result<Vec<FoundWakeup<'s>>, HubError> {
        let reading = scan.reading;
        // Without the list, no pull request is known to fail or to be fixed.
        let Some(pull_requests) = &reading.pull_requests else {
            return Ok(Vec::new());
        };
        let mut failing = BTreeSet::new();
        let mut found = Vec::new();
        for card in &reading.cards {
            let links = reading.notes.get(&card.key).map(|note| note.prs.as_slice());
            let links = links.unwrap_or_default();
            let fails_for_card = pull_requests.iter().filter(|line| {
                let fails = line.check == CheckResult::Fails;
                let is_linked = links.iter().any(|link| line.is_named_by(link));
                fails && is_linked
            });
            for line in fails_for_card {
                let wakeup = Wakeup::PrCheckFailed {
                    card: card.key.as_str().to_owned(),
                    repo: line.name_with_owner.clone(),
                    pr: line.number,
                };
                let id = wakeup.make_id();
                let was_failing = file.wakeups.iter().any(|entry| entry.id == id);
                failing.insert(id);
                if was_failing {
                    continue;
                }
                // A failed check goes to the run that has the worker now.
                let owner = find_owning_run(scan.runs, &card.workers, Timestamp::MAX);
                let reader = owner.and_then(|owner| find_reading_run(scan.runs, owner));
                let runs = reader.into_iter().collect();
                found.push(FoundWakeup { wakeup, runs });
            }
        }
        file.wakeups.retain(|entry| {
            let is_failed_check = entry.id.starts_with(CHECK_FAILED_PREFIX);
            !is_failed_check || failing.contains(&entry.id)
        });
        Ok(found)
    }

    // `find_wakeups` drops the entry once its pull request stops failing.
    fn is_kept_past_age(&self, id: &str) -> bool {
        id.starts_with(CHECK_FAILED_PREFIX)
    }
}

/// Approval requests that were pending at the last read and have
/// finished, each for the run of the session that filed it. It saves
/// the requests pending now. A request that is approved or running is
/// kept until it ends, and a finished one whose run is not open until
/// `KEPT_FOR` after the request last changed.
struct FinishedRequests;

impl WakeupSource for FinishedRequests {
    // An unread log may own the filer, and another run would get the
    // line. No new request is saved then, so one filed and answered
    // while a log cannot be read prints no line.
    fn can_trust(&self, reads: &ScanReads) -> bool {
        reads.has_every_log
    }

    fn find_wakeups<'s>(
        &self,
        scan: &Scan<'s>,
        file: &mut WakeupFile,
    ) -> Result<Vec<FoundWakeup<'s>>, HubError> {
        let reading = scan.reading;
        let runs = scan.runs;
        let now = scan.now;
        let saved = &file.pending_requests;
        let find_saved = |id: &str| saved.iter().find(|entry| entry.id == id);
        let mut pending: Vec<PendingRequest> = reading
            .approvals
            .iter()
            .map(|line| {
                let saved = find_saved(&line.id);
                // A filer that ended while its request waited is still known.
                let saved_session = saved.and_then(|entry| entry.session.clone());
                let session = line.session.clone().or(saved_session);
                let seen = saved.map_or(now, |entry| entry.seen);
                // Each scan looks for the owning run until one is found. A
                // run that is not open is saved too, so the request waits
                // for it.
                let saved_run = saved.and_then(|entry| entry.run.clone());
                let run = saved_run.or_else(|| {
                    find_owning_run(runs, session.as_slice(), seen)
                        .map(|owner| owner.run.path().to_owned())
                });
                PendingRequest {
                    id: line.id.clone(),
                    session,
                    seen,
                    run,
                }
            })
            .collect();
        let is_listed = |id: &str| reading.approvals.iter().any(|line| line.id == id);
        let left: Vec<&PendingRequest> =
            saved.iter().filter(|entry| !is_listed(&entry.id)).collect();
        let mut found = Vec::new();
        if left.is_empty() {
            file.pending_requests = pending;
            return Ok(found);
        }
        let listed = scan
            .tools
            .requests
            .list_saved_requests(now)
            .map_err(|source| HubError::File {
                path: scan.tools.requests.folder().to_owned(),
                source,
            })?;
        let find_request = |id: &str| listed.requests.iter().find(|request| request.id == id);
        for entry in left {
            let Some(request) = find_request(&entry.id) else {
                // A file that did not parse may be this request, half written.
                if listed.bad_files > 0 {
                    pending.push(entry.clone());
                }
                continue;
            };
            let has_finished = !request.is_open && !request.may_be_open;
            if !has_finished {
                pending.push(entry.clone());
                continue;
            }
            // While the owning run is not open, the request waits for it,
            // since another run with the filer's name never filed it.
            let owner = match entry.run.as_deref() {
                Some(path) => runs.iter().find(|run| run.run.path() == path),
                None => find_owning_run(runs, entry.session.as_slice(), entry.seen),
            };
            if let Some(run) = owner.and_then(|owner| find_reading_run(runs, owner)) {
                let wakeup = Wakeup::RequestFinished {
                    ref_id: request.reference(),
                    state: request.state.clone(),
                    summary: request.summary.clone(),
                };
                found.push(FoundWakeup {
                    wakeup,
                    runs: vec![run],
                });
                continue;
            }
            let is_recent = request
                .changed
                .is_some_and(|changed| now.duration_since(changed) < KEPT_FOR);
            if is_recent {
                pending.push(entry.clone());
            }
        }
        file.pending_requests = pending;
        Ok(found)
    }
}

/// A worker slot that is free now, when every slot was taken at the
/// last read or a todo card became ready since. It saves this read's
/// slots and ready cards, so the first read saves them and finds
/// nothing.
struct FreedSlot;

impl WakeupSource for FreedSlot {
    // A short card list would make every ready card look new.
    fn can_trust(&self, reads: &ScanReads) -> bool {
        reads.has_every_card
    }

    fn find_wakeups<'s>(
        &self,
        scan: &Scan<'s>,
        file: &mut WakeupFile,
    ) -> Result<Vec<FoundWakeup<'s>>, HubError> {
        let Some(board) = scan.reading.board.as_ref() else {
            return Ok(Vec::new());
        };
        let ready: Vec<CardKey> = scan
            .reading
            .cards
            .iter()
            .filter(|card| is_ready_todo(card))
            .map(|card| card.key.clone())
            .collect();
        let has_room = board.active < board.active_limit;
        let wakeup = Wakeup::CapacityAvailable {
            active: board.active,
            limit: board.active_limit,
            ready_todo: ready.len(),
        };
        let saved = file.capacity.take();
        let was_full = saved.as_ref().is_some_and(|saved| saved.full);
        let has_new_ready_card = saved
            .as_ref()
            .is_some_and(|saved| ready.iter().any(|key| !saved.ready.contains(key)));
        file.capacity = Some(SeenCapacity {
            full: !has_room,
            ready,
        });
        let is_news = was_full || has_new_ready_card;
        let is_found = has_room && is_news;
        if !is_found {
            return Ok(Vec::new());
        }
        // A freed slot has no card, so every open run hears of it.
        let runs = scan.runs.iter().filter(|run| run.is_open).collect();
        Ok(vec![FoundWakeup { wakeup, runs }])
    }
}

/// Tells whether the card is a todo card that could start now.
fn is_ready_todo(card: &CardLine) -> bool {
    let is_todo = card.stage == Stage::Todo;
    let state = card.state.as_ref();
    let is_ready = state.is_some_and(|state| state.readiness == Readiness::Ready);
    is_todo && is_ready
}

/// Cards whose branch is behind its base or conflicts with it in text,
/// each for the run that gets the card's worker's lines, once per card
/// and base commit. With no such run, the rebase is saved with
/// `no_hub_since`, which keeps its first time, and handed once a run
/// gets the worker's lines. A structural conflict gives none, since the
/// user settles it.
struct NeededRebases;

impl WakeupSource for NeededRebases {
    // An unread log may own the card's worker. A short card list cannot
    // tell which saved rebases are still needed.
    fn can_trust(&self, reads: &ScanReads) -> bool {
        reads.has_every_log && reads.has_every_card
    }

    fn find_wakeups<'s>(
        &self,
        scan: &Scan<'s>,
        file: &mut WakeupFile,
    ) -> Result<Vec<FoundWakeup<'s>>, HubError> {
        let reading = scan.reading;
        let runs = scan.runs;
        let now = scan.now;
        let mut needed = BTreeSet::new();
        let mut found = Vec::new();
        for card in &reading.cards {
            let Some(check) = reading.base_checks.get(&card.key) else {
                continue;
            };
            let needs_rebase = matches!(
                check.state,
                MergeTreeState::CleanBehind { .. } | MergeTreeState::TextConflict { .. }
            );
            if !needs_rebase {
                continue;
            }
            let wakeup = Wakeup::RebaseNeeded {
                card: card.key.as_str().to_owned(),
                state: check.state.clone(),
                base_commit: check.base_commit.clone(),
            };
            let id = wakeup.make_id();
            needed.insert(id.clone());
            let entry = file.wakeups.iter_mut().find(|entry| entry.id == id);
            let has_entry = entry.is_some();
            let handed = entry.filter(|entry| entry.no_hub_since.is_none());
            if let Some(handed) = handed {
                // The 7 days count from the last read that needed it.
                handed.at = now;
                continue;
            }
            // Like a failed check, a rebase goes to the run that has the
            // worker now, so a saved one reaches a hub that starts later.
            let owner = find_owning_run(runs, &card.workers, Timestamp::MAX);
            match owner.and_then(|owner| find_reading_run(runs, owner)) {
                Some(run) => found.push(FoundWakeup {
                    wakeup,
                    runs: vec![run],
                }),
                None if has_entry => {}
                None => file.wakeups.push(HandedWakeup {
                    id,
                    at: now,
                    no_hub_since: Some(now),
                }),
            }
        }
        // A handed rebase stays 7 days after the last read that needed it,
        // or the next scan hands it again for the same base commit. A
        // saved one goes once its branch no longer needs a rebase.
        file.wakeups.retain(|entry| {
            let is_rebase = entry.id.starts_with(REBASE_NEEDED_PREFIX);
            let is_needed = needed.contains(&entry.id);
            let was_handed = entry.no_hub_since.is_none();
            let is_recent = now.duration_since(entry.at) < KEPT_FOR;
            !is_rebase || is_needed || (was_handed && is_recent)
        });
        Ok(found)
    }

    // `find_wakeups` drops a handed entry 7 days after its card last
    // needed it, and a saved one at once.
    fn is_kept_past_age(&self, id: &str) -> bool {
        id.starts_with(REBASE_NEEDED_PREFIX)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::thread;

    use super::*;

    /// Lets one test at a time write stand-ins and start processes. A
    /// process started while another test's stand-in is open for writing
    /// keeps that file open, and running the stand-in then fails with
    /// "Text file busy".
    static PROCESS_LOCK: Mutex<()> = Mutex::new(());

    /// Holds `PROCESS_LOCK` until the guard drops. A test that panicked
    /// while holding it does not fail the tests after it.
    fn lock_processes() -> MutexGuard<'static, ()> {
        PROCESS_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An empty folder named for one test. The test removes it at its
    /// end.
    fn make_test_folder(test: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("hub-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Tells whether `pid` still runs. A process that ended but was not
    /// reaped yet shows the state `Z` and counts as ended.
    fn is_process_running(pid: &str) -> bool {
        let output = Command::new("ps")
            .args(["-o", "stat=", "-p", pid])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&output.stdout);
        let is_listed = !state.trim().is_empty();
        is_listed && !state.trim_start().starts_with('Z')
    }

    /// A stand-in `hub` in `folder` that runs this shell script.
    fn write_stand_in(folder: &Path, script: &str) -> PathBuf {
        let program = folder.join("hub");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    /// Waits up to 5 seconds for `is_done`, so a stand-in that fails
    /// fails the test instead of hanging it.
    fn wait_until(is_done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let is_before_deadline = || Instant::now() < deadline;
        while !is_done() && is_before_deadline() {
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// A scan hung on a slow drive often waits in a program it started,
    /// such as `card`. Killing only the scan would leave that program
    /// running, so the next scans would pile up behind it.
    #[test]
    fn start_scan_when_idle_kills_scan_group() {
        let _processes = lock_processes();
        let folder = make_test_folder("wakeups-kill-group");
        // A stand-in scan that starts a program and waits for it.
        let pid_file = folder.join("sleep.pid");
        let script = format!(
            "sleep 600 &\necho $! > '{pid}.new'\nmv '{pid}.new' '{pid}'\nwait",
            pid = pid_file.display(),
        );
        let program = write_stand_in(&folder, &script);
        let log = folder.join("wake.log");
        let child = background::start_in_background(&program, &[], &log).unwrap();
        wait_until(|| pid_file.exists());
        let sleep_pid = fs::read_to_string(&pid_file).unwrap();
        let started = Instant::now();
        let mut scan = Some(StartedScan { child, started });

        let line = start_scan_when_idle(&program, &log, &mut scan, started + SCAN_LIMIT);

        assert_eq!(line.as_deref(), Some("wake scan killed after 10 minutes"));
        scan.unwrap().child.wait().unwrap();
        wait_until(|| !is_process_running(sleep_pid.trim()));
        assert!(!is_process_running(sleep_pid.trim()));
        fs::remove_dir_all(&folder).unwrap();
    }

    /// A board read takes over a minute on a large board. A start that
    /// waited for the scan would stall the watch's 5-second checks, and
    /// a scan killed before `SCAN_LIMIT` would never finish, so no hub
    /// would hear of anything.
    #[test]
    fn start_scan_when_idle_leaves_scan_running() {
        let _processes = lock_processes();
        let folder = make_test_folder("wakeups-young-scan");
        // A start that waits for the scan would block for 3 seconds.
        let program = write_stand_in(&folder, "exec sleep 3");
        let log = folder.join("wake.log");
        let started = Instant::now();
        let mut scan = None;

        start_scan_when_idle(&program, &log, &mut scan, started);
        let after_start = scan.as_mut().unwrap().child.try_wait().unwrap();
        let line = start_scan_when_idle(&program, &log, &mut scan, started + SCAN_EVERY);

        assert!(after_start.is_none());
        assert_eq!(line, None);
        let mut child = scan.unwrap().child;
        assert!(matches!(child.try_wait(), Ok(None)));
        child.kill().unwrap();
        child.wait().unwrap();
        fs::remove_dir_all(&folder).unwrap();
    }

    /// The watch must start a new scan a minute after the last one began,
    /// or every change after the first scan is lost. A scan at every
    /// 5-second check would read the whole board back to back.
    #[test]
    fn start_scan_when_idle_restarts_ended_scan() {
        let _processes = lock_processes();
        let folder = make_test_folder("wakeups-restart");
        let calls = folder.join("calls");
        let program = write_stand_in(&folder, &format!("echo scan >> '{}'", calls.display()));
        let log = folder.join("wake.log");
        let started = Instant::now();
        let mut scan = None;
        // Waits for the scan started last, then counts every scan's line.
        let count_scans = |scan: &mut Option<StartedScan>| {
            scan.as_mut().unwrap().child.wait().unwrap();
            fs::read_to_string(&calls).unwrap().lines().count()
        };
        start_scan_when_idle(&program, &log, &mut scan, started);
        assert_eq!(count_scans(&mut scan), 1);

        let early = Duration::from_secs(1);
        let early_line = start_scan_when_idle(&program, &log, &mut scan, started + early);
        let early_scans = count_scans(&mut scan);
        let line = start_scan_when_idle(&program, &log, &mut scan, started + SCAN_EVERY);

        assert_eq!((early_line, early_scans), (None, 1));
        assert_eq!((line, count_scans(&mut scan)), (None, 2));
        fs::remove_dir_all(&folder).unwrap();
    }
}
