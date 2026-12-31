//! Keeps the hub's memory as one append-only log. The log is
//! `events.jsonl`, and this file folds it into a `Memory` value. Read
//! `append_event` and `load_memory` first. Each line is one JSON object,
//! such as
//! `{"at":"2026-11-11T03:14:40Z","event":"read","name":"docs-fix","archive":"report-docs-fix.2214.read"}`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::HubError;
use super::run_folder::RunFolder;
use crate::external::cards::{CardBoardCounts, CardKey};
use crate::external::git::ChangedFile;
use crate::external::programs::SessionRef;

/// The longest reason a line keeps, so each line stays one small write.
const REASON_LIMIT: usize = 300;

/// A message's file name without its state, such as
/// `docs-fix.20261110-221502.1`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct MessageId(pub(crate) String);

/// One line of the event log.
#[derive(Serialize, Deserialize)]
pub(crate) struct Event {
    pub at: Timestamp,
    // Writes the fields of `kind` beside `at` in the same object.
    #[serde(flatten)]
    pub kind: EventKind,
}

/// What happened, written as the line's `event` field in snake case.
#[derive(Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(crate) enum EventKind {
    /// `run_next` printed the version of NAME's report modified at
    /// `mtime_ns`.
    Announced { name: String, mtime_ns: u64 },
    /// The watch found that the version of NAME's report modified at
    /// `mtime_ns` waited 10 minutes with no `run_next` line, while the
    /// run's hub ran. The next `run_next` call prints it as a missed report.
    ReportMissed { name: String, mtime_ns: u64 },
    /// `run_read` archived NAME's report as `archive`.
    Read { name: String, archive: String },
    /// A message waits in `sends/` until NAME can take it.
    Held { name: String, id: MessageId },
    /// The message reached NAME through `via`.
    Delivered {
        name: String,
        id: MessageId,
        via: Via,
    },
    /// Herdr failed after it may have taken the text.
    Unsure {
        name: String,
        id: MessageId,
        reason: String,
    },
    /// The message was not sent, because Herdr turned it down, the
    /// session is gone, or a reopen of it failed.
    NotSent {
        name: String,
        id: MessageId,
        reason: String,
    },
    /// The message to NAME now waits for `to`, its successor.
    Moved {
        name: String,
        id: MessageId,
        to: String,
    },
    /// `run_next` printed NAME's blocked state number `state_seq`.
    BlockedSeen { name: String, state_seq: u64 },
    /// `run_next` told the hub with this session ID to hand off.
    /// `program` is the session's program as
    /// `ProgramName::to_saved_name` names it. Logs written before
    /// programs were saved have none.
    HubContextTold {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        program: Option<String>,
    },
    /// `run_next` printed that the `card board` counts went over their
    /// limit, or the run's first minute pass found them over and printed
    /// nothing.
    BoardOver {
        #[serde(flatten)]
        counts: CardBoardCounts,
    },
    /// The minute pass saw the `card board` counts back within their
    /// limit, or within it at the run's first pass.
    BoardUnder {
        #[serde(flatten)]
        counts: CardBoardCounts,
    },
    /// `run_next` printed that NAMES became `state`, `to-close` or
    /// `to-park`.
    Listed { state: String, names: Vec<String> },
    /// The minute pass saw NAMES leave the state they were listed in.
    Unlisted { names: Vec<String> },
    /// `run_next` printed that a merge left `card` open for `why`.
    MergeWaitTold { card: CardKey, why: String },
    /// `run_handoff` started `new` after `old`, whose tab is `tab`, or
    /// `run_adopt` made `new` take over `old`. `review` is the handoff
    /// for the session review of `old`, which `run_next` with
    /// `start_reviews` set starts once that tab closes. Logs written
    /// before reviews started this way have none. `run` is the folder
    /// of the auto run whose hub `old` was, set only by `run_adopt`.
    /// `old_session` is `old`'s session ID, which tells this handoff
    /// apart from a later session that reuses `old`'s name. Logs
    /// written before sessions were recorded have none. `old_program`
    /// is that session's program and `new_program` the one `new` runs
    /// in, as `ProgramName::to_saved_name` names them. Logs written
    /// before programs were saved have neither.
    Handoff {
        old: String,
        tab: String,
        new: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old_session: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old_program: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_program: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        review: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<PathBuf>,
    },
    /// `run_next` printed that it started `reviewer` to review the old
    /// hub `old`, or found that review already running.
    ReviewStarted { old: String, reviewer: String },
    /// `run_next` printed that the review of the old hub `old` did not
    /// start.
    ReviewFailed { old: String, reason: String },
    /// `run_next`, run by the hub `hub`, printed that the older hub
    /// `old` runs with no `handoff` event. Logs written before `hub`
    /// was recorded have none.
    UnadoptedHubSeen {
        old: String,
        #[serde(default)]
        hub: String,
    },
    /// NAME's tab `tab` closed after its parked record was saved.
    Parked {
        name: String,
        session: String,
        tab: String,
    },
    /// A parked NAME started again in a new tab.
    Reopened { name: String, session: String },
    /// `run_launch` or `run_start` started the worker NAME, or
    /// `run_adopt` took it on, so the watch watches it and it owes a
    /// report. `after` is the worker that started NAME as its
    /// successor, which the watch then stops watching. `owed_from` is
    /// the newest report an adopted worker wrote before the adopt,
    /// which still counts.
    WorkerAdded {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owed_from: Option<Timestamp>,
        /// What started the worker. A line written before this field
        /// existed has none and reads as `launch`.
        #[serde(default)]
        source: StartSource,
    },
    /// The watch prodded NAME once for the report it owes since
    /// `since`, and NAME sat idle 10 more minutes without it. The next
    /// `run_next` call prints it.
    ProdUnanswered { name: String, since: Timestamp },
    /// `run_next` printed the unanswered prod of NAME for `since`.
    UnansweredTold { name: String, since: Timestamp },
    /// The tidy pass closed NAME's tab `tab`, for `why`.
    Closed {
        name: String,
        tab: String,
        why: String,
    },
    /// `run_next` held the timed message `id` from `file` for NAMES.
    TimedHeld {
        id: String,
        file: PathBuf,
        names: Vec<String>,
    },
    /// `run_next` printed the line for the timed message `id`.
    TimedTold { id: String },
    /// `run_report` saved NAME's report, with the fields of its header
    /// when it has one. `files`, `tree_hash` and `dirty` come from git,
    /// never from the header, and `tree_hash` is missing outside a
    /// linked worktree and when git failed.
    ReportRecorded {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<ReportStatus>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        #[serde(default)]
        checks: Vec<CheckRun>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        review: Option<ReportReview>,
        #[serde(default)]
        files: Vec<ChangedFile>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tree_hash: Option<String>,
        /// Without a `tree_hash`, `files` is empty and `dirty` is
        /// false, and neither says anything about the worktree.
        #[serde(default)]
        dirty: bool,
    },
    /// `hub gate verify` ran the card's checks on `tree_hash`.
    ChecksRan {
        card: CardKey,
        tree_hash: String,
        passed: bool,
    },
    /// `hub gate review` saved SESSION's verdict on `tree_hash`.
    ReviewRecorded {
        card: CardKey,
        session: String,
        verdict: ReviewVerdict,
        tree_hash: String,
    },
    /// A review asked for changes at the card's correction limit.
    CorrectionLimitReached { card: CardKey, rounds: u8 },
    /// `hub gate promote` moved the card to in-review. `tree_hash` is
    /// missing after an override, which reads no tree.
    CardPromoted {
        card: CardKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tree_hash: Option<String>,
        overridden: bool,
    },
}

/// The result a session gives in its report's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReportStatus {
    /// Work goes on.
    Checkpoint,
    Completed,
    /// The session waits for an answer.
    NeedsInput,
    Blocked,
}

/// One check a session ran, with the exit code it reports.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CheckRun {
    pub cmd: String,
    pub exit: i32,
}

/// A reviewer's verdict in a report's header.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ReportReview {
    pub verdict: ReviewVerdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The reviewer's count named `p0`, 0 when left out. It is saved
    /// as given, and nothing here gives it a meaning.
    #[serde(default)]
    pub p0: u32,
    /// The reviewer's count named `p1`, saved as `p0` is.
    #[serde(default)]
    pub p1: u32,
}

/// What a reviewer decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReviewVerdict {
    Approved,
    ChangesRequested,
    Blocked,
}

/// Which command delivered a message.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Via {
    Send,
    Next,
    Inbox,
}

/// What started a worker, written in snake case, such as `start`.
/// `hub launch` and `hub adopt` write `launch`, `hub start` writes
/// `start`, and no command writes `queue` yet, which is for the
/// pickup queue.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartSource {
    #[default]
    Launch,
    Start,
    Queue,
}

/// A held timed message whose line `run_next` has not printed.
#[derive(Debug)]
pub(crate) struct UntoldTimed {
    pub file: PathBuf,
    pub sessions: usize,
}

/// What the hub remembers, folded from the log in file order, later
/// events winning.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    /// The `mtime_ns` of each name's last announced report.
    pub announced: BTreeMap<String, u64>,
    /// The `mtime_ns` of each name's last report the watch found
    /// missed.
    pub missed: BTreeMap<String, u64>,
    /// The `state_seq` of each name's last printed blocked state.
    pub blocked_seen: BTreeMap<String, u64>,
    /// Hub sessions told to hand off. A line from an older log names
    /// no program, so the session ID's shape gives it.
    pub hub_context_told: BTreeSet<SessionRef>,
    /// The `card board` counts were over their limit at the last crossing.
    pub board_over: bool,
    /// A minute pass read `card board`, so a later pass can tell a
    /// crossing from the counts the run started with.
    pub board_known: bool,
    /// The state, `to-close` or `to-park`, each name was last listed in.
    pub listed: BTreeMap<String, String>,
    /// The reason `run_next` last printed for each card a merge left
    /// open, so a new reason prints again.
    pub merge_wait_told: BTreeMap<CardKey, String>,
    /// Timed messages held but whose line has not printed, by ID.
    pub timed_untold: BTreeMap<String, UntoldTimed>,
    /// How many `read` events the log holds, for the minute pass.
    pub read_count: usize,
    /// When `run_read` last archived each name's report.
    pub last_read: BTreeMap<String, Timestamp>,
    /// When a message last reached each name.
    pub last_delivered: BTreeMap<String, Timestamp>,
    /// The name of every old hub a `handoff` event named, so the tidy
    /// pass keeps its tab in scope even after a later handoff or adopt
    /// names another.
    pub handed_off_names: BTreeSet<String>,
    /// The OpenCode session ID of every old hub a `handoff` event
    /// named, so a running session that reuses an old hub's name does not
    /// inherit that handoff.
    pub handed_off_sessions: BTreeSet<String>,
    /// When a `handoff` event last named each old hub, by its OpenCode
    /// session ID.
    pub last_handoff: BTreeMap<String, Timestamp>,
    /// The run folder of each adopted auto hub, by hub name, so
    /// `run_clean` can close the workspaces of the sessions that run
    /// started.
    pub auto_runs: BTreeMap<String, PathBuf>,
    /// The review handoff of each old hub whose review has neither
    /// started nor failed.
    pub reviews_due: BTreeMap<String, PathBuf>,
    /// Each pair of a hub and an older hub that `run_next`, run by
    /// that hub, already named as left without a handoff. Each new hub
    /// hears once of every old hub still open.
    pub unadopted_seen: BTreeSet<(String, String)>,
    /// Each worker the watch watches, by name.
    pub workers: BTreeMap<String, AddedWorker>,
    /// The `since` of each name's last unanswered prod.
    pub unanswered: BTreeMap<String, Timestamp>,
    /// The `since` of each name's last unanswered prod `run_next`
    /// printed.
    pub unanswered_told: BTreeMap<String, Timestamp>,
    /// The review block of each name's newest report that had one.
    pub reviews: BTreeMap<String, ReportedReview>,
    /// The time of each name's newest report with no review block.
    pub plain_reports: BTreeMap<String, Timestamp>,
}

/// A review block with the time and dirty flag of its report.
#[derive(Clone, Debug)]
pub(crate) struct ReportedReview {
    pub review: ReportReview,
    pub at: Timestamp,
    /// The report came from a worktree with uncommitted changes.
    pub dirty: bool,
}

impl Memory {
    /// Adds the read and handoff times of another run's memory, keeping
    /// the later time for each session. A worker reports only to its
    /// own hub, so the board and its clean dialog need the times of
    /// every running hub's run to tell how long ago each session
    /// finished.
    pub(crate) fn add_finish_times(&mut self, other: Memory) {
        keep_later_times(&mut self.last_read, other.last_read);
        keep_later_times(&mut self.last_handoff, other.last_handoff);
    }
}

/// Adds each time in `other` to `times`, keeping the later of the two
/// when both hold the same key.
fn keep_later_times(times: &mut BTreeMap<String, Timestamp>, other: BTreeMap<String, Timestamp>) {
    for (key, at) in other {
        times
            .entry(key)
            .and_modify(|kept| *kept = (*kept).max(at))
            .or_insert(at);
    }
}

/// A worker that `run_launch`, `run_start` or `run_adopt` added to
/// the run.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AddedWorker {
    /// When the run added it.
    pub at: Timestamp,
    /// When its first owed report starts counting. That is `at`, or
    /// for an adopted worker its newest report before the adopt.
    pub owed_from: Timestamp,
}

/// Adds one line to the log in a single write. Writes a newline first
/// when the file does not end in one, so a cut-off line never joins
/// the next.
pub(crate) fn append_event(run: &RunFolder, event: &Event) -> Result<(), HubError> {
    append_json_line(run, event)
}

/// Adds any value as one JSON line to the log, as `append_event` does.
/// The watch writes its own kinds of event with it, which
/// `load_memory` skips.
pub(crate) fn append_json_line(run: &RunFolder, value: &impl Serialize) -> Result<(), HubError> {
    let log = run.path().join("events.jsonl");
    let wrap_file_error = |source: io::Error| HubError::File {
        path: log.clone(),
        source,
    };
    let mut line = serde_json::to_string(value).map_err(|error| wrap_file_error(error.into()))?;
    line.push('\n');
    let ends_cut_off = match fs::read(&log) {
        Ok(existing) => existing.last().is_some_and(|last| *last != b'\n'),
        Err(source) if source.kind() == io::ErrorKind::NotFound => false,
        Err(source) => return Err(wrap_file_error(source)),
    };
    if ends_cut_off {
        line.insert(0, '\n');
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(wrap_file_error)?;
    file.write_all(line.as_bytes()).map_err(wrap_file_error)
}

/// Returns the first 300 characters of a reason for an event.
pub(crate) fn cut_reason(reason: &str) -> String {
    reason.chars().take(REASON_LIMIT).collect()
}

/// Folds every line of the log that parses into the memory. A missing
/// log is an empty memory.
pub(crate) fn load_memory(run: &RunFolder) -> Result<Memory, HubError> {
    let log = run.read_optional_file("events.jsonl")?;
    Ok(fold_events(log.lines().filter_map(parse_event_line)))
}

/// Builds the memory from events in file order.
fn fold_events(events: impl IntoIterator<Item = Event>) -> Memory {
    let mut memory = Memory::default();
    for event in events {
        match event.kind {
            EventKind::Announced { name, mtime_ns } => {
                memory.announced.insert(name, mtime_ns);
            }
            EventKind::ReportMissed { name, mtime_ns } => {
                memory.missed.insert(name, mtime_ns);
            }
            EventKind::BlockedSeen { name, state_seq } => {
                memory.blocked_seen.insert(name, state_seq);
            }
            EventKind::HubContextTold { session, program } => {
                // A program this version does not know runs no hub it
                // can tell, so its line is left out.
                if let Some(told) = SessionRef::from_saved(session, program.as_deref()) {
                    memory.hub_context_told.insert(told);
                }
            }
            EventKind::Read { name, .. } => {
                memory.last_read.insert(name, event.at);
                memory.read_count += 1;
            }
            EventKind::BoardOver { .. } => {
                memory.board_over = true;
                memory.board_known = true;
            }
            EventKind::BoardUnder { .. } => {
                memory.board_over = false;
                memory.board_known = true;
            }
            EventKind::MergeWaitTold { card, why } => {
                memory.merge_wait_told.insert(card, why);
            }
            EventKind::TimedHeld { id, file, names } => {
                let sessions = names.len();
                memory
                    .timed_untold
                    .insert(id, UntoldTimed { file, sessions });
            }
            EventKind::TimedTold { id } => {
                memory.timed_untold.remove(&id);
            }
            EventKind::Listed { state, names } => {
                for name in names {
                    memory.listed.insert(name, state.clone());
                }
            }
            EventKind::Unlisted { names } => {
                for name in names {
                    memory.listed.remove(&name);
                }
            }
            EventKind::Delivered { name, .. } => {
                memory.last_delivered.insert(name, event.at);
            }
            EventKind::Handoff {
                old,
                old_session,
                review,
                run,
                ..
            } => {
                if let Some(review) = review {
                    memory.reviews_due.insert(old.clone(), review);
                }
                if let Some(run) = run {
                    memory.auto_runs.insert(old.clone(), run);
                }
                memory.handed_off_names.insert(old);
                if let Some(old_session) = old_session {
                    memory.last_handoff.insert(old_session.clone(), event.at);
                    memory.handed_off_sessions.insert(old_session);
                }
            }
            EventKind::ReviewStarted { old, .. } | EventKind::ReviewFailed { old, .. } => {
                memory.reviews_due.remove(&old);
            }
            EventKind::UnadoptedHubSeen { old, hub } => {
                memory.unadopted_seen.insert((hub, old));
            }
            EventKind::WorkerAdded {
                name,
                after,
                owed_from,
                ..
            } => {
                if let Some(after) = after {
                    memory.workers.remove(&after);
                }
                let added = AddedWorker {
                    at: event.at,
                    owed_from: owed_from.unwrap_or(event.at),
                };
                memory.workers.insert(name, added);
            }
            EventKind::ProdUnanswered { name, since } => {
                memory.unanswered.insert(name, since);
            }
            EventKind::UnansweredTold { name, since } => {
                memory.unanswered_told.insert(name, since);
            }
            EventKind::ReportRecorded {
                name,
                review: Some(review),
                dirty,
                ..
            } => {
                let reported = ReportedReview {
                    review,
                    at: event.at,
                    dirty,
                };
                memory.reviews.insert(name, reported);
            }
            EventKind::ReportRecorded {
                name, review: None, ..
            } => {
                memory.plain_reports.insert(name, event.at);
            }
            EventKind::Held { .. }
            | EventKind::Unsure { .. }
            | EventKind::NotSent { .. }
            | EventKind::Moved { .. }
            | EventKind::Parked { .. }
            | EventKind::Reopened { .. }
            | EventKind::Closed { .. }
            | EventKind::ChecksRan { .. }
            | EventKind::ReviewRecorded { .. }
            | EventKind::CorrectionLimitReached { .. }
            | EventKind::CardPromoted { .. } => {}
        }
    }
    memory
}

/// Turns one log line into an event, or `None` for a cut-off line or
/// an event this version does not know, so an older hub reads a newer
/// hub's log.
fn parse_event_line(line: &str) -> Option<Event> {
    serde_json::from_str(line).ok()
}
