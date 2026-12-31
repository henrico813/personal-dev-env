//! Moves reports and notes through the run folder. It does the
//! work of `hub read`, `hub report` and `hub note`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use jiff::Zoned;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::external::cards::CardKey;
use crate::external::git::{self, ChangedFile, GitError};
use crate::sessions::facts;
use crate::sessions::starting::find_project_by_repo;
use crate::shared::Outcome;
use crate::shared::events::{self, CheckRun, Event, EventKind, ReportReview, ReportStatus};
use crate::shared::proposals::{FollowUp, ProposalStore};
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

/// Writes a session's report whole, so the hub never reads half of it,
/// then records it as a `ReportRecorded` event.
/// The report takes the agent name Herdr gives the session that runs
/// this command, as `facts::find_own_agent` finds it, so a session
/// cannot report under a wrong name.
///
/// The header is checked before anything is written. The report is
/// written before git is read, so a git failure still saves it and
/// adds a `worktree not recorded` line. Follow-up notes are saved
/// last, after the event, so a failed save never loses the report.
///
/// # Errors
///
/// `HubError::NotDone` for empty text, which writes nothing, so an
/// empty standard input never blanks a real report. The errors of
/// `parse_header`, which also write nothing. The errors of
/// `facts::find_own_agent`, and `HubError::NotDone` when Herdr's name
/// is not an agent name. `HubError::PartlyDone` when the report was
/// written and its event was not, or when both were and its follow-up
/// notes were not saved. The second exits 1, and its text says to
/// send the report again once, which saves the notes.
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
    let (status, summary, checks, review, notes) = match header {
        Some(header) => (
            Some(header.status),
            header.summary,
            header.checks,
            header.review,
            header.follow_up_notes,
        ),
        None => (None, None, Vec::new(), None, Vec::new()),
    };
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
    let report_line = format!(
        "report {} written, {} lines",
        name.as_str(),
        text.lines().count()
    );
    let mut lines = vec![report_line.clone()];
    if let Some(message) = git_failure {
        lines.push(format!("worktree not recorded: {message}"));
    }
    if !notes.is_empty() {
        let saved = save_follow_up_notes(tools, &name, &request.folder, &notes, now);
        let notes_line = saved.map_err(|error| HubError::PartlyDone {
            done: report_line,
            // Exit 1 whatever the cause, since exit 3 says nothing was written.
            error: Box::new(HubError::Exited {
                code: 1,
                next_step: format!(
                    "follow-up notes not saved: {error}; send the report again once to save them"
                ),
            }),
        })?;
        lines.push(notes_line);
    }
    Ok(Outcome { lines })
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
    /// Notes on work outside the card. They stay out of the event and
    /// are saved for the next groom run.
    follow_up_notes: Vec<ReportedNote>,
}

/// One checked item of a header's `follow_up_notes`.
struct ReportedNote {
    note: String,
    file: String,
}

/// The card and project a report's follow-up notes are saved under.
struct NoteSource {
    /// `None` when the session's name starts with no key the board holds.
    card: Option<CardKey>,
    project: String,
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
/// the YAML parser accepts it, so a newer session can report to an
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
    let follow_up_notes = read_follow_up_notes(&fields)?;
    Ok(Some(Header {
        status,
        summary,
        checks,
        review,
        follow_up_notes,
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

/// Returns the checked `follow_up_notes`, or none for a header
/// without the field. One note too many is refused, never cut, so the
/// session picks which notes matter.
fn read_follow_up_notes(fields: &Map<String, Value>) -> Result<Vec<ReportedNote>, HubError> {
    const FIELD: &str = "follow_up_notes";
    let notes = match fields.get(FIELD) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(notes)) => notes,
        Some(_) => return Err(make_header_refusal(FIELD, "not a list")),
    };
    if notes.len() > FOLLOW_UP_NOTE_LIMIT {
        let problem = format!("{} notes, at most {FOLLOW_UP_NOTE_LIMIT}", notes.len());
        return Err(make_header_refusal(FIELD, &problem));
    }
    let read_note = |given: &Value| {
        let note = given.get("note")?.as_str()?.to_owned();
        let file = given.get("file")?.as_str()?.to_owned();
        Some(ReportedNote { note, file })
    };
    let checked: Option<Vec<ReportedNote>> = notes.iter().map(read_note).collect();
    checked.ok_or_else(|| make_header_refusal(FIELD, "each note needs a `note` and a `file`"))
}

/// Saves a report's follow-up notes under the session's card and
/// project, and returns the line that says where they went. A session
/// with no card and no project saves none, since `hub groom` reads
/// notes by project.
fn save_follow_up_notes(
    tools: &Tools<'_>,
    name: &AgentName,
    folder: &Path,
    notes: &[ReportedNote],
    now: &Zoned,
) -> Result<String, HubError> {
    let Some(source) = find_note_source(tools, name, folder)? else {
        return Ok("follow-up notes not saved: no card and no project".to_owned());
    };
    let at = now.timestamp();
    let follow_ups: Vec<FollowUp> = notes
        .iter()
        .map(|reported| {
            let card = source.card.clone();
            FollowUp::new(&source.project, card, &reported.file, &reported.note, at)
        })
        .collect();
    ProposalStore::new(tools.state_folder).save_follow_ups(&follow_ups)?;
    // Two notes with the same text and file share one line, so count
    // IDs, as the file holds them.
    let distinct_ids: BTreeSet<&str> = follow_ups.iter().map(|note| note.id.as_str()).collect();
    Ok(format!(
        "follow-up notes saved for {}: {}",
        source.project,
        distinct_ids.len()
    ))
}

/// Returns the card and project of the session `name`, which reports
/// from `folder`, or `None` when it has neither. The card is the key
/// the name starts with, when the board holds it. The project is the
/// card's, else the `hub-projects.toml` row whose `repo` is the main
/// checkout of the repository that holds `folder`.
fn find_note_source(
    tools: &Tools<'_>,
    name: &AgentName,
    folder: &Path,
) -> Result<Option<NoteSource>, HubError> {
    // A name with no key's shape, such as `docs-fix`, costs no
    // `card list` call.
    let listed_card = match CardKey::find_in_name(name.as_str()) {
        Some(key) => {
            let cards = tools.cards.list_cards()?;
            cards.into_iter().find(|card| card.key == key)
        }
        None => None,
    };
    if let Some(card) = listed_card {
        return Ok(Some(NoteSource {
            card: Some(card.key),
            project: card.project,
        }));
    }
    let main_checkout =
        git::find_main_checkout(folder).map_err(|error| HubError::NotDone(error.to_string()))?;
    let Some(main_checkout) = main_checkout else {
        return Ok(None);
    };
    let project = find_project_by_repo(tools.projects_file, &main_checkout)?;
    Ok(project.map(|project| NoteSource {
        card: None,
        project,
    }))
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
