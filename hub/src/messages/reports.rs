//! Moves reports and notes through the run folder. It does the
//! work of `hub read`, `hub report` and `hub note`.

use std::fs;
use std::path::{Path, PathBuf};

use jiff::Zoned;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::external::cards::CardKey;
use crate::external::git::{self, ChangedFile, GitError};
use crate::sessions::facts;
use crate::sessions::lifecycle::is_card_review_session;
use crate::shared::Outcome;
use crate::shared::events::{self, CheckRun, Event, EventKind, ReportReview, ReportStatus};
use crate::shared::gate_record::{self, GateRead};
use crate::shared::run_folder::RunFolder;
use crate::shared::{AgentName, HubError, Tools};

/// What `hub read` reads, and where its note goes.
pub struct ReadRequest {
    pub name: AgentName,
    /// A line for `notes.md`, stamped with the read time.
    pub note: Option<String>,
    pub card: CardChoice,
}

/// Which card, if any, gets the note as a Log line.
pub enum CardChoice {
    NoCard,
    /// The key in the session's name.
    FromName,
    Given(CardKey),
}

/// What `hub report` saves, and where it runs.
pub struct ReportRequest {
    pub text: String,
    /// Skips the header, so a bad header is saved as plain text and the
    /// event gets no status.
    pub raw: bool,
    /// The folder the command runs in. The linked worktree that holds
    /// it gives the changed files and the tree hash.
    pub folder: PathBuf,
}

/// Prints a report, archives it, logs the note and lists the other
/// unread reports. The report is renamed before it is read, so one
/// written meanwhile stays unread.
///
/// # Errors
///
/// `HubError::NotDone` when NAME has no unread report, and
/// `HubError::Usage` when `--card` is given with no key and the
/// session's name has no key either. Both change nothing. If a step
/// after the archive fails, the error is `HubError::PartlyDone` and
/// names the archive. A second `hub read` no longer finds the report.
/// A failed `card note` comes last, after the `notes.md` line.
pub fn run_read(
    tools: &Tools<'_>,
    run: &RunFolder,
    request: &ReadRequest,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let name = request.name.as_str();
    let card_key = match &request.card {
        CardChoice::NoCard => None,
        CardChoice::FromName => Some(CardKey::find_in_name(name).ok_or_else(|| {
            HubError::Usage(format!("{name} holds no card key; pass --card KEY"))
        })?),
        CardChoice::Given(key) => Some(key.clone()),
    };
    let Some(archive) = run.archive_report(&request.name, now)? else {
        return Err(HubError::NotDone(format!("no unread report from {name}")));
    };
    let archive_name = archive
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let make_archived_but_error = |error: HubError| HubError::PartlyDone {
        done: format!("archived {archive_name}"),
        error: Box::new(error),
    };
    let read = Event {
        at: now.timestamp(),
        kind: EventKind::Read {
            name: name.to_owned(),
            archive: archive_name.clone(),
        },
    };
    events::append_event(run, &read).map_err(make_archived_but_error)?;
    if let Some(note) = &request.note {
        run.append_note_line(note, now)
            .map_err(make_archived_but_error)?;
    }
    let text = fs::read_to_string(&archive).map_err(|source| {
        make_archived_but_error(HubError::File {
            path: archive.clone(),
            source,
        })
    })?;
    let others = run.list_reports(now).map_err(make_archived_but_error)?;
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    lines.push(if others.is_empty() {
        "unread: -".to_owned()
    } else {
        let names: Vec<&str> = others.iter().map(|report| report.name.as_str()).collect();
        format!("unread: {}", names.join(" "))
    });
    // clap lets `--card` through only with `--note`.
    if let (Some(key), Some(note)) = (card_key, &request.note) {
        tools
            .cards
            .add_note(&key, note)
            .map_err(|error| make_archived_but_error(error.into()))?;
    }
    Ok(Outcome { lines })
}

/// Writes a worker's report whole, so the hub never reads half of it,
/// then records it as a `ReportRecorded` event.
/// The report takes the agent name Herdr gives the session that runs
/// this command, as `facts::find_own_agent` finds it, so a worker
/// cannot report under a wrong name.
///
/// The header is checked before anything is written. The report is
/// written before git is read, so a git failure still saves it and
/// adds a `worktree not recorded` line. A report with no review block
/// from a session whose name starts with a card key adds the session to
/// the card's gate record, when the card has one. A card review session
/// is never added, even after a question with no review block, so its
/// review is not refused as a worker's.
///
/// # Errors
///
/// `HubError::NotDone` for empty text, which writes nothing, so an
/// empty standard input never blanks a real report. The errors of
/// `parse_header`, which also write nothing. The errors of
/// `facts::find_own_agent`, and `HubError::NotDone` when Herdr's name
/// is not an agent name. `HubError::PartlyDone` when the report was
/// written and its event was not.
pub fn run_report(
    tools: &Tools<'_>,
    run: &RunFolder,
    request: &ReportRequest,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let text = request.text.as_str();
    if text.trim().is_empty() {
        return Err(HubError::NotDone(
            "empty report; nothing written".to_owned(),
        ));
    }
    let header = if request.raw {
        None
    } else {
        parse_header(text)?
    };
    let agent = facts::find_own_agent(tools, tools.own_session)?;
    let name: AgentName = agent.name.parse().map_err(HubError::NotDone)?;
    run.write_report(&name, text)?;
    let (worktree, git_failure) = match read_worktree_record(&request.folder) {
        Ok(record) => (record, None),
        Err(error) => (WorktreeRecord::default(), Some(error.to_string())),
    };
    let (status, summary, checks, review) = match header {
        Some(header) => (
            Some(header.status),
            header.summary,
            header.checks,
            header.review,
        ),
        None => (None, None, Vec::new(), None),
    };
    let is_review_session = is_card_review_session(name.as_str());
    let is_worker_report = review.is_none() && !is_review_session;
    let recorded = Event {
        at: now.timestamp(),
        kind: EventKind::ReportRecorded {
            name: name.as_str().to_owned(),
            status,
            summary,
            checks,
            review,
            files: worktree.files,
            tree_hash: worktree.tree_hash,
            dirty: worktree.dirty,
        },
    };
    events::append_event(run, &recorded).map_err(|error| HubError::PartlyDone {
        done: format!("report {} written", name.as_str()),
        error: Box::new(error),
    })?;
    let mut lines = vec![format!(
        "report {} written, {} lines",
        name.as_str(),
        text.lines().count()
    )];
    if let Some(message) = git_failure {
        lines.push(format!("worktree not recorded: {message}"));
    }
    let card_key = CardKey::find_in_name(name.as_str());
    if let Some(key) = card_key
        && is_worker_report
    {
        let added = add_reporter_to_gate_record(tools, &key, &name);
        if let Err(error) = added {
            let line = format!("{} worker not added to gate record: {error}", key.as_str());
            lines.push(line);
        }
    }
    Ok(Outcome { lines })
}

/// Adds NAME to the workers of KEY's gate record. A card with no record
/// is left alone, and no lock file is made for it.
fn add_reporter_to_gate_record(
    tools: &Tools<'_>,
    key: &CardKey,
    name: &AgentName,
) -> Result<(), HubError> {
    if let GateRead::Missing = gate_record::find_gate_record(tools.state_folder, key)? {
        return Ok(());
    }
    gate_record::update_gate_record(tools.state_folder, key, |record| {
        let worker = name.as_str().to_owned();
        if let Some(record) = record {
            let has_worker = record.workers.contains(&worker);
            if !has_worker {
                record.workers.push(worker);
            }
        }
        Ok(())
    })
}

/// Adds a line stamped with the real local time to `notes.md`. When
/// the day changed, it adds a date heading first.
pub fn run_note(run: &RunFolder, text: &str, now: &Zoned) -> Result<Outcome, HubError> {
    let stamp = run.append_note_line(text, now)?;
    Ok(Outcome::from_line(format!("noted {stamp}")))
}

/// The checked header of a structured report.
struct Header {
    status: ReportStatus,
    /// One line, with no white space around it.
    summary: Option<String>,
    checks: Vec<CheckRun>,
    review: Option<ReportReview>,
}

/// What git says about the worktree a report comes from.
#[derive(Default)]
struct WorktreeRecord {
    files: Vec<ChangedFile>,
    /// `None` when no linked worktree holds the folder or git failed.
    tree_hash: Option<String>,
    dirty: bool,
}

/// The most follow-up notes one report may carry.
const FOLLOW_UP_NOTE_LIMIT: usize = 3;

/// Returns the checked header of a structured report, or `None` for a
/// report with no header. A field it does not know is ignored once
/// the YAML parser accepts it, so a newer worker can report to an
/// older hub.
///
/// # Errors
///
/// `HubError::NotDone` with the one line
/// `report header: <field>: <problem>` for the first field that fails,
/// such as an unknown `status` word, or `completed` with no check that
/// exited 0.
fn parse_header(text: &str) -> Result<Option<Header>, HubError> {
    let Some(yaml) = find_header_text(text)? else {
        return Ok(None);
    };
    let parsed = serde_saphyr::from_str::<Value>(&yaml).map_err(|error| {
        // The parser prints the place in the text on more lines, and
        // starts its first line with its own `error` word.
        let message = error.to_string();
        let first_line = message.lines().next().unwrap_or("cannot be read");
        let problem = first_line.strip_prefix("error: ").unwrap_or(first_line);
        make_header_refusal("yaml", problem)
    })?;
    let Value::Object(fields) = parsed else {
        return Err(make_header_refusal("yaml", "not a map of fields"));
    };
    let Some(status) = read_header_field::<ReportStatus>(&fields, "status")? else {
        return Err(make_header_refusal("status", "missing"));
    };
    let summary =
        read_header_field::<String>(&fields, "summary")?.map(|given| given.trim().to_owned());
    let has_line_break = summary.as_deref().is_some_and(|line| line.contains('\n'));
    if has_line_break {
        return Err(make_header_refusal("summary", "more than one line"));
    }
    let checks = read_header_field::<Vec<CheckRun>>(&fields, "checks")?.unwrap_or_default();
    let is_completed = status == ReportStatus::Completed;
    let has_passed_check = checks.iter().any(|check| check.exit == 0);
    if is_completed && !has_passed_check {
        return Err(make_header_refusal(
            "checks",
            "completed needs a check with exit 0",
        ));
    }
    let review = read_header_field::<ReportReview>(&fields, "review")?;
    check_follow_up_notes(&fields)?;
    Ok(Some(Header {
        status,
        summary,
        checks,
        review,
    }))
}

/// Returns the header's YAML, the lines between a first line of `---`
/// and the next such line, or `None` when the first line is not `---`.
/// A header with no closing line is refused, since its worker would
/// otherwise report no status without knowing.
fn find_header_text(text: &str) -> Result<Option<String>, HubError> {
    let mut lines = text.lines();
    let first_line = lines.next().unwrap_or_default();
    if first_line.trim_end() != "---" {
        return Ok(None);
    }
    let mut header_lines: Vec<&str> = Vec::new();
    for line in lines {
        if line.trim_end() == "---" {
            return Ok(Some(header_lines.join("\n")));
        }
        header_lines.push(line);
    }
    Err(make_header_refusal("---", "no closing line"))
}

/// Reads one header field as `T`, and names the field when its value
/// is wrong. A field that is missing or null gives `None`.
fn read_header_field<T: DeserializeOwned>(
    fields: &Map<String, Value>,
    field: &str,
) -> Result<Option<T>, HubError> {
    match fields.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value(value.clone())
            .map(Some)
            .map_err(|error| make_header_refusal(field, &error.to_string())),
    }
}

/// Checks `follow_up_notes`, which this command keeps out of the
/// event. One note too many is refused, never cut, so the worker picks
/// which notes matter.
fn check_follow_up_notes(fields: &Map<String, Value>) -> Result<(), HubError> {
    const FIELD: &str = "follow_up_notes";
    let notes = match fields.get(FIELD) {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::Array(notes)) => notes,
        Some(_) => return Err(make_header_refusal(FIELD, "not a list")),
    };
    if notes.len() > FOLLOW_UP_NOTE_LIMIT {
        let problem = format!("{} notes, at most {FOLLOW_UP_NOTE_LIMIT}", notes.len());
        return Err(make_header_refusal(FIELD, &problem));
    }
    let has_note_and_file = |note: &Value| {
        ["note", "file"]
            .iter()
            .all(|key| note.get(key).is_some_and(Value::is_string))
    };
    if notes.iter().all(has_note_and_file) {
        return Ok(());
    }
    Err(make_header_refusal(
        FIELD,
        "each note needs a `note` and a `file`",
    ))
}

/// Builds the one-line refusal of a bad header. It names the field, so
/// the worker knows what to fix.
fn make_header_refusal(field: &str, problem: &str) -> HubError {
    HubError::NotDone(format!("report header: {field}: {problem}"))
}

/// Returns what git says about the linked worktree that holds
/// `folder`. A folder in no linked worktree, such as a main checkout,
/// gives an empty record.
fn read_worktree_record(folder: &Path) -> Result<WorktreeRecord, GitError> {
    let worktrees = git::find_card_worktrees(&[folder.to_owned()], None)?;
    // A worktree made inside another holds the folder too, and has the
    // longer path.
    let innermost = worktrees
        .into_iter()
        .max_by_key(|worktree| worktree.as_os_str().len());
    let Some(worktree) = innermost else {
        return Ok(WorktreeRecord::default());
    };
    let base_ref = git::find_default_branch(&worktree)?;
    let files = git::list_changed_files(&worktree, &base_ref)?;
    let (tree_hash, dirty) = git::read_tree_hash_and_dirty_flag(&worktree)?;
    Ok(WorktreeRecord {
        files,
        tree_hash: Some(tree_hash),
        dirty,
    })
}
