//! Holds the wait list and the session waits. The wait list holds
//! everything that waits on the user. The session waits come from
//! `hub/session-waits.json` in the state folder. A session wait is a
//! flag with its reason, or a question that no card holds. Read
//! `list_waits` first, then `sync_marks`, then `save_session_wait` and
//! `close_session_wait`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::board::card_state::NextStep;
use crate::board::queue::{ApprovalLine, CardLine};
use crate::decisions::question_numbers::Batch;
use crate::decisions::questions::{OpenQuestion, split_open_items};
use crate::external::cards::CardKey;
use crate::external::herdr::{Agent, AgentStatus, Herdr};
use crate::sessions::hub_names;
use crate::shared::run_folder::{take_file_lock, write_file_whole};
use crate::shared::{HubError, Tools};
use crate::watch::list_run_hubs;

/// The folder in the state folder that holds the three files below.
const FOLDER: &str = "hub";
const FILE_NAME: &str = "session-waits.json";
const LOCK_NAME: &str = "session-waits.json.lock";
/// The wait log, which only grows.
const LOG_NAME: &str = "session-waits-log.jsonl";

/// Whether a record is a flag or a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SessionWaitKind {
    Flag,
    Question,
}

/// One record of `session-waits.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SessionWait {
    /// `flag:<session>` or `sq:<n>`. `save_session_wait` sets it, so a
    /// caller leaves it empty.
    pub id: String,
    pub kind: SessionWaitKind,
    pub session: String,
    /// The session's pane when the wait was saved.
    pub pane_id: String,
    /// One line, the reason of a flag or the title of a question.
    pub text: String,
    /// The whole question file's text, for a question only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    pub asked_at: Timestamp,
    /// The session that ran the command, or `unknown` when Herdr cannot
    /// name it.
    pub by: String,
    /// That session's run folder, or `None` when it has none.
    pub run: Option<PathBuf>,
    /// Whether `sync_marks` last found the session gone. The board read
    /// works it out again, and only a failed board read uses this value.
    pub gone: bool,
}

impl SessionWait {
    /// Returns the lines of a question under its title, blank lines
    /// left out, as a card keeps a question's lines. A flag has none.
    pub(crate) fn list_question_lines(&self) -> Vec<String> {
        let text = self.question.as_deref().unwrap_or_default();
        text.lines()
            .map(str::trim_end)
            .filter(|line| !line.trim().is_empty())
            .skip(1)
            .map(str::to_owned)
            .collect()
    }
}

/// What `session-waits.json` holds.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SessionWaitFile {
    /// Whether each "needs you" mark set before waits were saved has
    /// been turned into a wait, which the first pass of `sync_marks`
    /// does.
    pub migrated: bool,
    /// The number the next question record takes.
    pub next_id: u32,
    pub waits: Vec<SessionWait>,
}

impl Default for SessionWaitFile {
    fn default() -> SessionWaitFile {
        SessionWaitFile {
            migrated: false,
            next_id: 1,
            waits: Vec::new(),
        }
    }
}

/// Why a wait ends, with the reason or the answer the log keeps.
pub(crate) enum WaitEnd {
    Unflagged(String),
    Answered(String),
    Dropped(String),
}

/// One line of the wait log.
#[derive(Serialize)]
struct LogLine<'a> {
    time: Timestamp,
    /// `saved`, `replaced`, `unflagged`, `answered` or `dropped`, and
    /// for a proposal `accepted`, `edited`, `declined` or `stale`.
    event: &'static str,
    id: &'a str,
    session: &'a str,
    text: &'a str,
    by: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    answer: Option<String>,
    /// The text a second flag replaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    old_text: Option<String>,
}

/// A wait asked longer ago than this comes before the newer ones.
const OLD_AFTER: SignedDuration = SignedDuration::from_hours(24);
/// What a blocked pane's wait says when no line of it could be read.
pub(crate) const BLOCKED_TEXT: &str = "blocked, waits for you in its tab";
/// The text of the wait `sync_marks` saves for a mark set before
/// waits were saved, which has no reason.
const OLD_MARK_TEXT: &str = "flagged before 1.0, no reason saved";
/// Who saved such a wait, since no session did.
const OLD_MARK_SAVER: &str = "hub";
/// Follows the text of a wait whose session Herdr no longer lists.
const GONE_SUFFIX: &str = " (session gone)";
/// What a card's wait says when the card's title could not be read.
const UNTITLED_TEXT: &str = "no title read";

/// The kind of a wait, in the order the wait list shows the kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WaitKind {
    Fault,
    Approval,
    Question,
    SessionQuestion,
    Tab,
    Proposal,
    Card,
    Review,
}

/// One row of the wait list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Wait {
    /// Such as `apv:A1c57b6`, `DEMO-12:2`, `sq:7`, `flag:docs-fix` or
    /// `proposal:0a1b`.
    pub id: String,
    pub kind: WaitKind,
    /// A question's Q number, or `None` for a held question and for
    /// every other kind.
    pub number: Option<u8>,
    /// One line that says what is asked. Never empty.
    pub text: String,
    pub card: Option<CardKey>,
    pub session: Option<String>,
    /// `None` for a kind that keeps no time, such as an approval. A
    /// card question keeps only its day, so its time is that day's
    /// start in UTC.
    pub asked_at: Option<Timestamp>,
    /// What the user does about it, such as `/q` or `go docs-fix`. A
    /// card's wait holds its step's detail here, such as `no report for 2h`.
    pub answer_with: String,
}

impl Wait {
    /// Tells whether the wait was asked more than a day before `now`.
    /// A fault or an approval never counts, since both come first anyway.
    pub(crate) fn is_old(&self, now: Timestamp) -> bool {
        let comes_first = matches!(self.kind, WaitKind::Fault | WaitKind::Approval);
        let asked_long_ago = self
            .asked_at
            .is_some_and(|asked| now.duration_since(asked) > OLD_AFTER);
        !comes_first && asked_long_ago
    }

    /// Tells whether the text says Herdr no longer lists the wait's
    /// session, so no `go` command can reach it.
    pub(crate) fn names_gone_session(&self) -> bool {
        self.text.ends_with(GONE_SUFFIX)
    }
}

/// One fault in the hub itself, such as a stopped watcher.
pub(crate) struct Fault {
    /// Such as `fault:watcher`.
    pub id: String,
    pub text: String,
    /// The session the fault names, when it names one.
    pub session: Option<String>,
    /// The command that fixes it, such as `hub watch start`.
    pub answer_with: String,
}

/// One waiting proposal, as the wait list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProposalLine {
    /// The proposal's ID in the store, such as `0a1b`.
    pub id: String,
    /// The draft a refinement rewrites, or `None` for a suggested new card.
    pub card: Option<CardKey>,
    pub title: String,
}

/// Everything `list_waits` reads. The board read fills it.
pub(crate) struct WaitFacts<'a> {
    pub cards: &'a [CardLine],
    /// The open card questions that have no pick.
    pub questions: &'a [OpenQuestion],
    pub approvals: &'a [ApprovalLine],
    /// The waiting proposals, in the order the store lists them.
    pub proposals: &'a [ProposalLine],
    /// The saved records, with `gone` set as the caller last found it.
    pub session_waits: &'a [SessionWait],
    pub agents: &'a [Agent],
    pub faults: &'a [Fault],
    /// The newest line each blocked pane shows, by pane ID. A pane
    /// with no entry gets `BLOCKED_TEXT`.
    pub pane_lines: &'a BTreeMap<String, String>,
    /// The Q numbers `hub waiting` gave, by wait ID.
    pub numbers: &'a BTreeMap<String, u8>,
    pub now: Timestamp,
}

/// Returns everything that waits on the user, each wait once. A tab
/// whose card asks a question is left out, since that question is its
/// row. Faults come first, then approvals, then every wait older than a day with
/// the oldest first, then the rest by kind and by age within a kind.
/// The sort is stable, so faults, approvals and proposals keep the
/// order they came in.
pub(crate) fn list_waits(facts: &WaitFacts<'_>) -> Vec<Wait> {
    let mut waits: Vec<Wait> = facts.faults.iter().map(make_fault_wait).collect();
    waits.extend(facts.approvals.iter().map(make_approval_wait));
    waits.extend(
        facts
            .questions
            .iter()
            .map(|question| make_question_wait(question, facts.numbers)),
    );
    waits.extend(
        facts
            .session_waits
            .iter()
            .map(|record| make_record_wait(record, facts)),
    );
    waits.extend(list_pane_waits(facts));
    waits.extend(facts.proposals.iter().map(make_proposal_wait));
    waits.extend(facts.cards.iter().filter_map(make_card_wait));
    let asking_cards: BTreeSet<&CardKey> = facts
        .questions
        .iter()
        .map(|question| &question.key)
        .collect();
    waits.retain(|wait| {
        let is_tab = wait.kind == WaitKind::Tab;
        let has_asking_card = wait
            .card
            .as_ref()
            .is_some_and(|card| asking_cards.contains(card));
        !(is_tab && has_asking_card)
    });
    waits.sort_by_key(|wait| make_sort_key(wait, facts.now));
    waits
}

/// Returns the sort key of `wait`, which is its group, then its kind
/// where the group is ordered by kind, then the time it was asked.
fn make_sort_key(wait: &Wait, now: Timestamp) -> (u8, Option<WaitKind>, Timestamp) {
    let asked = wait.asked_at.unwrap_or(Timestamp::MAX);
    match wait.kind {
        WaitKind::Fault => (0, None, Timestamp::MIN),
        WaitKind::Approval => (1, None, Timestamp::MIN),
        _ if wait.is_old(now) => (2, None, asked),
        kind => (3, Some(kind), asked),
    }
}

fn make_fault_wait(fault: &Fault) -> Wait {
    let answer_with = match &fault.session {
        Some(session) => format!("go {session}"),
        None => fault.answer_with.clone(),
    };
    Wait {
        id: fault.id.clone(),
        kind: WaitKind::Fault,
        number: None,
        text: fault.text.clone(),
        card: None,
        session: fault.session.clone(),
        asked_at: None,
        answer_with,
    }
}

fn make_approval_wait(approval: &ApprovalLine) -> Wait {
    let text = match &approval.time_left {
        Some(time_left) => format!("{} ({time_left} left)", approval.summary),
        None => approval.summary.clone(),
    };
    Wait {
        id: format!("apv:{}", approval.reference),
        kind: WaitKind::Approval,
        number: None,
        text,
        card: None,
        session: approval.session.clone(),
        asked_at: None,
        answer_with: "/q".to_owned(), // Regent has no /qa screen yet, so this points to /q.
    }
}

/// Returns the wait of one proposal. It keeps no time, so a proposal
/// never moves up among the old waits and the proposals stay together.
fn make_proposal_wait(proposal: &ProposalLine) -> Wait {
    let text = match &proposal.card {
        Some(card) => format!("{} {}", card.as_str(), proposal.title),
        None => format!("[NEW CARD] {}", proposal.title),
    };
    Wait {
        id: format!("proposal:{}", proposal.id),
        kind: WaitKind::Proposal,
        number: None,
        text,
        card: proposal.card.clone(),
        session: None,
        asked_at: None,
        answer_with: "/qg".to_owned(),
    }
}

fn make_question_wait(question: &OpenQuestion, numbers: &BTreeMap<String, u8>) -> Wait {
    let id = format_question_id(question);
    let asked_at = question
        .asked_on
        .and_then(|day| day.to_zoned(TimeZone::UTC).ok())
        .map(|day| day.timestamp());
    Wait {
        number: numbers.get(&id).copied(),
        id,
        kind: WaitKind::Question,
        text: question.title.clone(),
        card: Some(question.key.clone()),
        session: None,
        asked_at,
        answer_with: "/q".to_owned(),
    }
}

/// Makes the wait of one saved record. A gone session's flag names
/// the command that ends it, since no tab is left to go to.
fn make_record_wait(record: &SessionWait, facts: &WaitFacts<'_>) -> Wait {
    let session = &record.session;
    let (kind, answer_with) = match record.kind {
        SessionWaitKind::Question => (WaitKind::SessionQuestion, "/q".to_owned()),
        SessionWaitKind::Flag if record.gone => {
            (WaitKind::Tab, format!("hub unflag {session} --why"))
        }
        SessionWaitKind::Flag => (WaitKind::Tab, format!("go {session}")),
    };
    let gone = if record.gone { GONE_SUFFIX } else { "" };
    Wait {
        id: record.id.clone(),
        kind,
        number: facts.numbers.get(&record.id).copied(),
        text: format!("{}{gone}", record.text),
        card: find_session_card(facts.cards, session),
        session: Some(session.clone()),
        asked_at: Some(record.asked_at),
        answer_with,
    }
}

/// Returns a wait for each named pane that is blocked and has no flag
/// record.
fn list_pane_waits(facts: &WaitFacts<'_>) -> Vec<Wait> {
    let flagged: BTreeSet<&str> = facts
        .session_waits
        .iter()
        .filter(|record| record.kind == SessionWaitKind::Flag)
        .map(|record| record.session.as_str())
        .collect();
    let mut waits = Vec::new();
    for agent in facts.agents {
        let has_no_name = agent.name.is_empty();
        let has_flag = flagged.contains(agent.name.as_str());
        let is_blocked = agent.status == AgentStatus::Blocked;
        if has_no_name || has_flag || !is_blocked {
            continue;
        }
        let line = facts.pane_lines.get(&agent.pane_id);
        waits.push(Wait {
            id: format!("blocked:{}:{}", agent.pane_id, agent.state_seq),
            kind: WaitKind::Tab,
            number: None,
            text: line.map_or(BLOCKED_TEXT, String::as_str).to_owned(),
            card: find_session_card(facts.cards, &agent.name),
            session: Some(agent.name.clone()),
            asked_at: None,
            answer_with: format!("go {}", agent.name),
        });
    }
    waits
}

/// Returns the card `session` works on, as the board read matched them.
fn find_session_card(cards: &[CardLine], session: &str) -> Option<CardKey> {
    cards
        .iter()
        .find(|card| card.workers.iter().any(|worker| worker == session))
        .map(|card| card.key.clone())
}

/// Makes the wait of a card whose next step is the user's and is no
/// question or approval, which have waits of their own. Its
/// `answer_with` holds the step's detail, such as `no report for 2h`,
/// or `card show KEY` when the step has none.
fn make_card_wait(card: &CardLine) -> Option<Wait> {
    let state = card.state.as_ref()?;
    let key = card.key.as_str();
    let detail = state.next_detail.clone();
    let show_card = format!("card show {key}");
    let has_title = !card.title.trim().is_empty();
    let title = if has_title {
        card.title.as_str()
    } else {
        UNTITLED_TEXT
    };
    let (kind, id, text, answer_with) = match state.next {
        NextStep::CheckStalled | NextStep::ResolveConflict | NextStep::ReapproveCard => (
            WaitKind::Card,
            format!("card:{key}"),
            title.to_owned(),
            detail.unwrap_or(show_card),
        ),
        NextStep::ReviewPr => (
            WaitKind::Review,
            format!("review:{key}"),
            format!("review {}", detail.as_deref().unwrap_or(title)),
            detail.unwrap_or(show_card),
        ),
        _ => return None,
    };
    Some(Wait {
        id,
        kind,
        number: None,
        text,
        card: Some(card.key.clone()),
        session: None,
        asked_at: None,
        answer_with,
    })
}

/// Returns the wait ID of a card question, such as `DEMO-12:2`.
fn format_question_id(question: &OpenQuestion) -> String {
    format!("{}:{}", question.key.as_str(), question.number)
}

/// Returns the Q number `batch` holds for each question, by wait ID,
/// for `WaitFacts::numbers`. A held question gets no entry.
pub(crate) fn list_wait_numbers(
    batch: &Batch,
    questions: &[OpenQuestion],
    session_waits: &[SessionWait],
) -> BTreeMap<String, u8> {
    let card_numbers = questions.iter().filter_map(|question| {
        let number = batch.find_card_question(question)?.number;
        Some((format_question_id(question), number))
    });
    let session_numbers = session_waits.iter().filter_map(|record| {
        let number = batch.find_session_question(record)?.number;
        Some((record.id.clone(), number))
    });
    card_numbers.chain(session_numbers).collect()
}

/// Returns whether the session of a wait is gone, which means the
/// Herdr reply in `agents` lists no session of that name and none is
/// parked under it. With no reply, no session counts as gone, and
/// neither does a session whose parked record cannot be opened.
pub(crate) fn is_session_gone(tools: &Tools<'_>, agents: Option<&[Agent]>, session: &str) -> bool {
    let Some(agents) = agents else {
        return false;
    };
    let is_listed = agents.iter().any(|agent| agent.name == session);
    let is_known_unparked = matches!(tools.parked.find_parked_record(session), Ok(None));
    !is_listed && is_known_unparked
}

/// Sets `gone` on each of `records` as `is_session_gone` finds it now,
/// so the wait list never waits for the watcher to say so.
pub(crate) fn set_gone_sessions(
    tools: &Tools<'_>,
    records: &mut [SessionWait],
    agents: Option<&[Agent]>,
) {
    for record in records {
        record.gone = is_session_gone(tools, agents, &record.session);
    }
}

/// Returns the newest line each blocked pane of this PC shows, by
/// pane ID, for `WaitFacts::pane_lines`. It reads no pane with a flag
/// record, whose text the wait has, and a pane that cannot be read or
/// shows nothing gets no entry.
pub(crate) fn read_pane_lines(
    herdr: &dyn Herdr,
    agents: &[Agent],
    session_waits: &[SessionWait],
) -> BTreeMap<String, String> {
    let flagged: BTreeSet<&str> = session_waits
        .iter()
        .filter(|record| record.kind == SessionWaitKind::Flag)
        .map(|record| record.session.as_str())
        .collect();
    let mut lines = BTreeMap::new();
    for agent in agents {
        let is_blocked = agent.status == AgentStatus::Blocked;
        let is_on_this_pc = agent.machine.is_none();
        let is_named = !agent.name.is_empty();
        let has_flag = flagged.contains(agent.name.as_str());
        let needs_line = is_blocked && is_on_this_pc && is_named && !has_flag;
        if !needs_line {
            continue;
        }
        let Ok(screen) = herdr.read_screen(&agent.name) else {
            continue;
        };
        let newest_line = screen
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty());
        if let Some(line) = newest_line {
            lines.insert(agent.pane_id.clone(), line.to_owned());
        }
    }
    lines
}

/// What one `sync_marks` pass changed, for the tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MarkChanges {
    /// The sessions whose pane got the mark.
    pub marked: Vec<String>,
    /// The sessions whose pane lost a mark with no wait behind it.
    pub cleared: Vec<String>,
    /// The sessions the first pass saved a wait for.
    pub migrated: Vec<String>,
    /// The IDs of the records whose session this pass found gone.
    pub gone: Vec<String>,
}

/// Marks each worker pane of this PC that is blocked or has a saved
/// wait, and clears every other worker's mark, removing no record and
/// changing no hub session's row. `agents` must be a whole reply of
/// Herdr, since a record whose session it lacks is saved as gone.
///
/// # Errors
///
/// `HubError::File` or the cards' error when a read or the first
/// pass's write fails, with no mark changed. Herdr's first error when
/// a mark could not be set or cleared, after every other pane was
/// tried, and then no record is saved as gone. `HubError::File` when
/// the last write, which saves the records found gone, fails after
/// the marks changed.
pub fn sync_marks(
    tools: &Tools<'_>,
    agents: &[Agent],
    now: Timestamp,
) -> Result<MarkChanges, HubError> {
    let state = tools.state_folder;
    let run_hubs = list_run_hubs(tools.runs_folder)?;
    let workers: Vec<&Agent> = agents
        .iter()
        .filter(|agent| is_worker_pane(agent, &run_hubs))
        .collect();
    let mut changes = MarkChanges::default();
    let mut file = read_session_waits(state)?;
    if !file.migrated {
        // The old marks get their waits here, before the loop below
        // clears any mark, so no flag set by hand is lost.
        (file, changes.migrated) = save_waits_for_old_marks(tools, agents, &file.waits, now)?;
    }
    let recorded: BTreeSet<&str> = file
        .waits
        .iter()
        .map(|record| record.session.as_str())
        .collect();
    let mut first_error = None;
    for agent in workers {
        let is_blocked = agent.status == AgentStatus::Blocked;
        let has_record = recorded.contains(agent.name.as_str());
        let needs_mark = is_blocked || has_record;
        let lacks_mark = needs_mark && !agent.marked;
        // A mark on idle or done is stale too while the pane works, or
        // the row would show it once the pane reaches that state.
        let has_any_mark = agent.marked || agent.marked_on_idle_or_done;
        let has_stale_mark = !needs_mark && has_any_mark;
        // No row here shows the word `away`, since only a front hub's
        // row does and every hub is left out.
        let result = if lacks_mark {
            let states = choose_marked_states(agent.status);
            tools.herdr.mark_needs_you(&agent.pane_id, states, false)
        } else if has_stale_mark {
            tools.herdr.clear_marks(&agent.pane_id, false)
        } else {
            continue;
        };
        match result {
            Ok(()) if needs_mark => changes.marked.push(agent.name.clone()),
            Ok(()) => changes.cleared.push(agent.name.clone()),
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    // A failed Herdr call changes no record, and the next pass tries
    // again.
    if let Some(error) = first_error {
        return Err(error.into());
    }
    let mut gone = BTreeMap::new();
    for record in &file.waits {
        let is_gone = is_session_gone(tools, Some(agents), &record.session);
        if is_gone == record.gone {
            continue;
        }
        gone.insert(record.id.clone(), is_gone);
        if is_gone {
            changes.gone.push(record.id.clone());
        }
    }
    if !gone.is_empty() {
        let update = WaitUpdate {
            gone,
            ..WaitUpdate::default()
        };
        update_session_waits(state, update)?;
    }
    Ok(changes)
}

/// Lists Herdr's agents and runs `sync_marks` on them, for a caller
/// that holds no list of its own.
///
/// # Errors
///
/// Herdr's error when the agents cannot be listed, and as `sync_marks`.
pub(crate) fn sync_marks_now(tools: &Tools<'_>, now: Timestamp) -> Result<MarkChanges, HubError> {
    let agents = tools.herdr.list_agents()?;
    sync_marks(tools, &agents, now)
}

/// Runs `sync_marks_now` for a command that just wrote a session
/// wait. Returns a line to print when it fails, since the write is
/// done and the watcher syncs the marks again each minute.
pub(crate) fn sync_marks_or_warn(tools: &Tools<'_>, now: Timestamp) -> Option<String> {
    let error = sync_marks_now(tools, now).err()?;
    Some(format!("Marks not synced: {error}"))
}

/// Tells whether `sync_marks` sets and clears the mark on the row of
/// `agent`. It does not for a hub session, whose row `hub flag` and
/// `hub unflag` mark themselves.
///
/// # Errors
///
/// `HubError::File` when a run's log cannot be read.
pub(crate) fn is_row_synced(tools: &Tools<'_>, agent: &Agent) -> Result<bool, HubError> {
    let run_hubs = list_run_hubs(tools.runs_folder)?;
    Ok(is_worker_pane(agent, &run_hubs))
}

/// Tells whether `sync_marks` may change the row of `agent`, which is
/// a named pane on this PC that is no hub session. Clearing a hub's
/// row would also remove its "hub busy" and "hub free" labels.
fn is_worker_pane(agent: &Agent, run_hubs: &BTreeSet<String>) -> bool {
    let has_hub_name = hub_names::is_hub_name(&agent.name);
    let is_run_hub = run_hubs.contains(&agent.name);
    let is_hub = has_hub_name || is_run_hub;
    is_local_pane(agent) && !is_hub
}

/// Tells whether `agent` is a named pane on this PC, the only kind
/// the first pass of `sync_marks` saves a wait for.
fn is_local_pane(agent: &Agent) -> bool {
    let is_named = !agent.name.is_empty();
    let is_on_this_pc = agent.machine.is_none();
    is_named && is_on_this_pc
}

/// Saves a flag wait for each pane of this PC marked by hand before
/// waits were saved, and sets `migrated` in the same write. Returns
/// the file it wrote and the sessions whose wait it added.
///
/// # Errors
///
/// `HubError::File` or the cards' error, changing nothing, when a
/// read or the write fails.
fn save_waits_for_old_marks(
    tools: &Tools<'_>,
    agents: &[Agent],
    records: &[SessionWait],
    now: Timestamp,
) -> Result<(SessionWaitFile, Vec<String>), HubError> {
    // A hub session flagged by hand gets its wait too, since a
    // saved record changes no row.
    let local_panes: Vec<&Agent> = agents.iter().filter(|agent| is_local_pane(agent)).collect();
    let old_marks = list_old_marks(tools, &local_panes, records, now)?;
    let update = WaitUpdate {
        added: old_marks,
        gone: BTreeMap::new(),
        sets_migrated: true,
    };
    update_session_waits(tools.state_folder, update)
}

/// Returns a flag wait for each of `panes` marked on idle or done
/// that has no flag record and whose session ID is on no card with
/// an open question. A mark on blocked alone gets no wait, since it
/// ends by itself when the pane works again.
///
/// # Errors
///
/// The cards' error when they cannot be listed.
fn list_old_marks(
    tools: &Tools<'_>,
    panes: &[&Agent],
    records: &[SessionWait],
    now: Timestamp,
) -> Result<Vec<SessionWait>, HubError> {
    let listed = tools.cards.list_cards()?;
    let questions = split_open_items(&listed).questions;
    let mut old_marks = Vec::new();
    for agent in panes {
        let has_flag = records.iter().any(|record| {
            let is_flag = record.kind == SessionWaitKind::Flag;
            let is_its_record = record.session == agent.name;
            is_flag && is_its_record
        });
        let asks_on_card = listed.iter().any(|card| {
            // A card lists its sessions by ID, so a pane with no ID is on no card.
            let is_its_card = agent
                .session_id
                .as_ref()
                .is_some_and(|session_id| card.sessions.contains(session_id));
            let has_question = questions.iter().any(|question| question.key == card.key);
            is_its_card && has_question
        });
        let is_marked = agent.marked_on_idle_or_done;
        let is_old_mark = is_marked && !has_flag && !asks_on_card;
        if !is_old_mark {
            continue;
        }
        old_marks.push(SessionWait {
            id: String::new(),
            kind: SessionWaitKind::Flag,
            session: agent.name.clone(),
            pane_id: agent.pane_id.clone(),
            text: OLD_MARK_TEXT.to_owned(),
            question: None,
            asked_at: now,
            by: OLD_MARK_SAVER.to_owned(),
            run: None,
            gone: false,
        });
    }
    Ok(old_marks)
}

/// Returns the states that show the mark, which are idle and done
/// unless the session is blocked. A blocked session gets it on
/// blocked alone, so the mark clears once the session works again.
pub(crate) fn choose_marked_states(status: AgentStatus) -> &'static [AgentStatus] {
    match status {
        AgentStatus::Blocked => &[AgentStatus::Blocked],
        AgentStatus::Working | AgentStatus::Idle | AgentStatus::Done | AgentStatus::Unknown => {
            &[AgentStatus::Idle, AgentStatus::Done]
        }
    }
}

/// Saves `wait` under the file's lock, so two commands at once lose
/// no record, and returns the ID it got, such as `flag:docs-fix` or
/// `sq:7`. A second flag for one session replaces the first, and the
/// log keeps the old text.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when the text is blank, or
/// the session already has a question with this title. `HubError::File`
/// when a file cannot be read, parsed or written.
pub(crate) fn save_session_wait(state: &Path, mut wait: SessionWait) -> Result<String, HubError> {
    if wait.text.trim().is_empty() {
        return Err(HubError::NotDone("a session wait needs text".to_owned()));
    }
    let folder = make_waits_folder(state)?;
    // The lock lasts until `_lock` drops at the end of this function.
    let _lock = take_file_lock(&folder.join(LOCK_NAME))?;
    let mut file = read_session_waits(state)?;
    let mut old_text = None;
    match wait.kind {
        SessionWaitKind::Flag => {
            wait.id = format!("flag:{}", wait.session);
            if let Some(place) = file.waits.iter().position(|saved| saved.id == wait.id) {
                old_text = Some(file.waits.remove(place).text);
            }
        }
        SessionWaitKind::Question => {
            // A rerun after a timeout or a handoff would otherwise add
            // a copy that stays listed after the user answers the first.
            if let Some(copy) = file
                .waits
                .iter()
                .find(|saved| asks_same_question(saved, &wait))
            {
                return Err(HubError::NotDone(format!(
                    "{} already asks '{}' as {}",
                    copy.session, copy.text, copy.id
                )));
            }
            wait.id = format!("sq:{}", file.next_id);
            file.next_id += 1;
        }
    }
    append_log_line(
        &folder,
        &LogLine {
            time: wait.asked_at,
            event: if old_text.is_some() {
                "replaced"
            } else {
                "saved"
            },
            id: &wait.id,
            session: &wait.session,
            text: &wait.text,
            by: &wait.by,
            reason: None,
            answer: None,
            old_text,
        },
    )?;
    let id = wait.id.clone();
    file.waits.push(wait);
    write_session_waits(&folder, &file)?;
    Ok(id)
}

/// Ends the wait with `id` and returns its record, or `None`, changing
/// nothing, when no record has the ID. The log line, with the reason or
/// the answer, `by` and `time`, is written before the record goes, so a
/// failure never loses an answer.
///
/// # Errors
///
/// `HubError::File` when a file cannot be read, parsed or written.
pub(crate) fn close_session_wait(
    state: &Path,
    id: &str,
    ended: WaitEnd,
    by: &str,
    time: Timestamp,
) -> Result<Option<SessionWait>, HubError> {
    let folder = make_waits_folder(state)?;
    // The lock lasts until `_lock` drops at the end of this function.
    let _lock = take_file_lock(&folder.join(LOCK_NAME))?;
    let mut file = read_session_waits(state)?;
    let Some(place) = file.waits.iter().position(|saved| saved.id == id) else {
        return Ok(None);
    };
    let wait = file.waits.remove(place);
    let (event, reason, answer) = match ended {
        WaitEnd::Unflagged(reason) => ("unflagged", Some(reason), None),
        WaitEnd::Answered(answer) => ("answered", None, Some(answer)),
        WaitEnd::Dropped(reason) => ("dropped", Some(reason), None),
    };
    append_log_line(
        &folder,
        &LogLine {
            time,
            event,
            id: &wait.id,
            session: &wait.session,
            text: &wait.text,
            by,
            reason,
            answer,
            old_text: None,
        },
    )?;
    write_session_waits(&folder, &file)?;
    Ok(Some(wait))
}

/// What `sync_marks` writes to the file. It can add a flag wait and
/// set `gone` and `migrated`, and it has no way to remove a record.
#[derive(Default)]
struct WaitUpdate {
    /// Flag waits to add, except one whose session has a flag by now.
    /// A first pass that finds `migrated` set adds none.
    added: Vec<SessionWait>,
    /// The new `gone` value of a record, by its ID.
    gone: BTreeMap<String, bool>,
    /// Sets `migrated` when true, and leaves it as it is when false.
    sets_migrated: bool,
}

/// Applies `update` to the file as it is now, under the lock, and
/// returns the file it wrote with the sessions whose wait it added. A
/// record another command saved or ended since the caller's read
/// stays as that command left it.
///
/// # Errors
///
/// `HubError::File`, changing nothing, when a file cannot be read,
/// parsed or written.
fn update_session_waits(
    state: &Path,
    update: WaitUpdate,
) -> Result<(SessionWaitFile, Vec<String>), HubError> {
    let folder = make_waits_folder(state)?;
    // The lock lasts until `_lock` drops at the end of this function.
    let _lock = take_file_lock(&folder.join(LOCK_NAME))?;
    let mut file = read_session_waits(state)?;
    // Another first pass wrote since the caller's read, so this pass
    // read the marks before that write. Its waits could name a session
    // unflagged since.
    let is_late_first_pass = update.sets_migrated && file.migrated;
    let waits_to_add = if is_late_first_pass {
        Vec::new()
    } else {
        update.added
    };
    let mut added_sessions = Vec::new();
    for mut wait in waits_to_add {
        wait.id = format!("flag:{}", wait.session);
        let has_flag = file.waits.iter().any(|saved| saved.id == wait.id);
        if has_flag {
            continue;
        }
        append_log_line(
            &folder,
            &LogLine {
                time: wait.asked_at,
                event: "saved",
                id: &wait.id,
                session: &wait.session,
                text: &wait.text,
                by: &wait.by,
                reason: None,
                answer: None,
                old_text: None,
            },
        )?;
        added_sessions.push(wait.session.clone());
        file.waits.push(wait);
    }
    for record in &mut file.waits {
        if let Some(is_gone) = update.gone.get(&record.id) {
            record.gone = *is_gone;
        }
    }
    file.migrated |= update.sets_migrated;
    write_session_waits(&folder, &file)?;
    Ok((file, added_sessions))
}

/// Reads `session-waits.json`, where a missing file is an empty one.
/// A reader needs no lock, since a write replaces the file by a rename.
///
/// # Errors
///
/// `HubError::File` when the file cannot be read or parsed. A writer
/// stops on it, so a damaged file is never written over.
pub(crate) fn read_session_waits(state: &Path) -> Result<SessionWaitFile, HubError> {
    let path = state.join(FOLDER).join(FILE_NAME);
    let wrap_io_error = |source| HubError::File {
        path: path.clone(),
        source,
    };
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| wrap_io_error(error.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(SessionWaitFile::default()),
        Err(error) => Err(wrap_io_error(error)),
    }
}

/// Tells whether a saved wait is a question with the session and the
/// title of a new one.
fn asks_same_question(saved: &SessionWait, wait: &SessionWait) -> bool {
    let is_question = saved.kind == SessionWaitKind::Question;
    let has_same_session = saved.session == wait.session;
    let has_same_title = saved.text == wait.text;
    is_question && has_same_session && has_same_title
}

/// Makes the folder that holds the file, its lock and its log, and
/// returns its path.
fn make_waits_folder(state: &Path) -> Result<PathBuf, HubError> {
    let folder = state.join(FOLDER);
    match fs::create_dir_all(&folder) {
        Ok(()) => Ok(folder),
        Err(source) => Err(HubError::File {
            path: folder,
            source,
        }),
    }
}

/// Adds `line` to the wait log in `folder` as one line of JSON.
fn append_log_line(folder: &Path, line: &LogLine<'_>) -> Result<(), HubError> {
    let path = folder.join(LOG_NAME);
    let wrap_io_error = |source| HubError::File {
        path: path.clone(),
        source,
    };
    let mut text = serde_json::to_string(line).map_err(|error| wrap_io_error(error.into()))?;
    text.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut log| log.write_all(text.as_bytes()))
        .map_err(wrap_io_error)
}

/// What one decision on a proposal adds to the wait log.
pub(crate) struct ProposalLogEntry<'a> {
    /// `accepted`, `edited`, `declined` or `stale`.
    pub event: &'static str,
    /// The proposal's ID, as the store names its file.
    pub proposal_id: &'a str,
    pub title: &'a str,
    /// The session that ran the command, or `unknown`.
    pub by: &'a str,
    /// Why the user declined.
    pub reason: Option<String>,
    /// What an accept did, `draft`, `todo` or the new card's key.
    pub answer: Option<String>,
    /// The Context and Acceptance Criteria an accept replaced.
    pub old_text: Option<String>,
}

/// Adds one line to the wait log for a decision on a proposal, with
/// the ID `proposal:<id>`. A review of the log then finds each
/// accept, and the session that ran it.
pub(crate) fn log_proposal_decision(
    state: &Path,
    now: Timestamp,
    entry: &ProposalLogEntry<'_>,
) -> Result<(), HubError> {
    let folder = make_waits_folder(state)?;
    let id = format!("proposal:{}", entry.proposal_id);
    let line = LogLine {
        time: now,
        event: entry.event,
        id: &id,
        session: "",
        text: entry.title,
        by: entry.by,
        reason: entry.reason.clone(),
        answer: entry.answer.clone(),
        old_text: entry.old_text.clone(),
    };
    append_log_line(&folder, &line)
}

/// Replaces `session-waits.json` in `folder` with `file`, whole.
fn write_session_waits(folder: &Path, file: &SessionWaitFile) -> Result<(), HubError> {
    let path = folder.join(FILE_NAME);
    let text = serde_json::to_string_pretty(file).map_err(|error| HubError::File {
        path: path.clone(),
        source: error.into(),
    })?;
    write_file_whole(&path, &text)
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::board::card_state::{CardState, Readiness};
    use crate::external::cards::Stage;
    use crate::sessions::test_values::make_agent;

    /// An empty state folder named for one test. The test removes it
    /// at its end.
    fn make_state_folder(test: &str) -> PathBuf {
        let state = std::env::temp_dir().join(format!("hub-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).unwrap();
        state
    }

    /// A question of `session` titled `text`, saved by `kanban-hub-7`.
    fn make_question(session: &str, text: &str) -> SessionWait {
        SessionWait {
            id: String::new(),
            kind: SessionWaitKind::Question,
            session: session.to_owned(),
            pane_id: format!("w1:{session}"),
            text: text.to_owned(),
            question: Some(format!("## {text}\n")),
            asked_at: "2026-12-24T10:02:00Z".parse().unwrap(),
            by: "kanban-hub-7".to_owned(),
            run: None,
            gone: false,
        }
    }

    /// A wait with no text tells the user nothing to act on, which is
    /// what a bare "needs you" mark did. It must leave no record.
    #[test]
    fn save_session_wait_refuses_empty_text() {
        let state = make_state_folder("waits-empty-text");

        let result = save_session_wait(&state, make_question("docs-fix", "  "));

        assert!(matches!(result, Err(HubError::NotDone(_))));
        assert!(read_session_waits(&state).unwrap().waits.is_empty());
        fs::remove_dir_all(&state).unwrap();
    }

    /// A file the hub cannot parse may still hold every wait on this
    /// PC. A save that started over from an empty list would write
    /// over them, so it must stop and leave the bytes as they are.
    #[test]
    fn save_session_wait_keeps_a_malformed_file() {
        let state = make_state_folder("waits-malformed");
        let path = state.join(FOLDER).join(FILE_NAME);
        fs::create_dir_all(state.join(FOLDER)).unwrap();
        fs::write(&path, "{\"waits\": [{\"id\": \"sq:3\"").unwrap();

        let result = save_session_wait(&state, make_question("docs-fix", "Deploy tonight?"));

        assert!(matches!(result, Err(HubError::File { .. })));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\"waits\": [{\"id\": \"sq:3\""
        );
        fs::remove_dir_all(&state).unwrap();
    }

    /// Every session on this PC saves into the one file, so two saves
    /// often run at once. A save that read the file before it held the
    /// lock would write its list over the other's record.
    #[test]
    fn save_session_wait_keeps_both_writers_records() {
        let state = make_state_folder("waits-two-writers");
        let writers = ["docs-fix", "build-fix", "pr-review", "site-fix"];

        // Each writer saves 25 questions while the others save theirs.
        thread::scope(|scope| {
            for session in writers {
                let state = &state;
                scope.spawn(move || {
                    for number in 0..25 {
                        let title = format!("Question {number}?");
                        save_session_wait(state, make_question(session, &title)).unwrap();
                    }
                });
            }
        });

        let file = read_session_waits(&state).unwrap();
        let mut ids: Vec<&str> = file.waits.iter().map(|wait| wait.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(file.waits.len(), 100);
        assert_eq!(ids.len(), 100);
        assert_eq!(file.next_id, 101);
        fs::remove_dir_all(&state).unwrap();
    }
    /// The facts of one test, each part empty until the test fills it.
    #[derive(Default)]
    struct SampleFacts {
        cards: Vec<CardLine>,
        questions: Vec<OpenQuestion>,
        approvals: Vec<ApprovalLine>,
        proposals: Vec<ProposalLine>,
        session_waits: Vec<SessionWait>,
        agents: Vec<Agent>,
        faults: Vec<Fault>,
        pane_lines: BTreeMap<String, String>,
        numbers: BTreeMap<String, u8>,
    }

    impl SampleFacts {
        /// Returns the wait list at noon UTC on 2026-12-24.
        fn list_waits(&self) -> Vec<Wait> {
            list_waits(&WaitFacts {
                cards: &self.cards,
                questions: &self.questions,
                approvals: &self.approvals,
                proposals: &self.proposals,
                session_waits: &self.session_waits,
                agents: &self.agents,
                faults: &self.faults,
                pane_lines: &self.pane_lines,
                numbers: &self.numbers,
                now: "2026-12-24T12:00:00Z".parse().unwrap(),
            })
        }

        /// Returns the ID of each wait of that list, in list order.
        fn list_wait_ids(&self) -> Vec<String> {
            self.list_waits().into_iter().map(|wait| wait.id).collect()
        }
    }

    /// An active card with the next step `next`, its detail and the
    /// one session that works on it.
    fn make_card(key: &str, next: NextStep, detail: &str, worker: &str) -> CardLine {
        CardLine {
            key: CardKey::try_from(key.to_owned()).unwrap(),
            stage: Stage::Active,
            project: "Demo".to_owned(),
            title: format!("Card {key}"),
            workers: vec![worker.to_owned()],
            state: Some(CardState {
                readiness: Readiness::InProgress,
                next,
                next_detail: Some(detail.to_owned()),
                needs_owner: next.needs_owner(),
                work_summary: None,
            }),
        }
    }

    /// Question 1 of the card `key`, asked on the day `asked_on`.
    fn make_card_question(key: &str, asked_on: &str) -> OpenQuestion {
        OpenQuestion {
            key: CardKey::try_from(key.to_owned()).unwrap(),
            project: "Demo".to_owned(),
            number: 1,
            title: "Push it now?".to_owned(),
            lines: Vec::new(),
            sessions: Vec::new(),
            asked_on: Some(asked_on.parse().unwrap()),
        }
    }

    /// A saved flag of `session`, asked at `asked_at`.
    fn make_flag(session: &str, asked_at: &str) -> SessionWait {
        SessionWait {
            id: format!("flag:{session}"),
            kind: SessionWaitKind::Flag,
            question: None,
            asked_at: asked_at.parse().unwrap(),
            ..make_question(session, "approve the proposed text in its pane")
        }
    }

    /// A saved question with the ID `sq:1`, asked at `asked_at`.
    fn make_saved_question(session: &str, asked_at: &str) -> SessionWait {
        SessionWait {
            id: "sq:1".to_owned(),
            asked_at: asked_at.parse().unwrap(),
            ..make_question(session, "Approve the title?")
        }
    }

    /// The stopped watcher's fault, which names no session.
    fn make_watcher_fault() -> Fault {
        Fault {
            id: "fault:watcher".to_owned(),
            text: "hub watcher stopped".to_owned(),
            session: None,
            answer_with: "hub watch start".to_owned(),
        }
    }

    /// The pending approval `A1c57b6`, whose session is gone.
    fn make_approval() -> ApprovalLine {
        ApprovalLine {
            reference: "A1c57b6".to_owned(),
            id: "request-1".to_owned(),
            summary: "app #20 merge".to_owned(),
            session: None,
            time_left: Some("2h".to_owned()),
        }
    }

    /// The waiting proposal `0a1b`, a refinement of the draft `DEMO-9`.
    fn make_proposal() -> ProposalLine {
        ProposalLine {
            id: "0a1b".to_owned(),
            card: Some(CardKey::try_from("DEMO-9".to_owned()).unwrap()),
            title: "Retry uploads".to_owned(),
        }
    }

    /// The user reads the list top down, so a fault that makes the
    /// list itself doubtful must come first and a review last. With
    /// every wait asked the same day, each kind must keep its place.
    #[test]
    fn list_waits_orders_every_kind() {
        let facts = SampleFacts {
            cards: vec![
                make_card("DEMO-4", NextStep::ReviewPr, "PR #348", "demo-4-impl"),
                make_card(
                    "DEMO-3",
                    NextStep::CheckStalled,
                    "no report for 2h",
                    "demo-3-impl",
                ),
            ],
            questions: vec![make_card_question("DEMO-1", "2026-12-24")],
            approvals: vec![make_approval()],
            proposals: vec![make_proposal()],
            session_waits: vec![
                make_flag("docs-fix", "2026-12-24T10:00:00Z"),
                make_saved_question("pr-143-review", "2026-12-24T09:00:00Z"),
            ],
            agents: vec![make_agent("build-fix", AgentStatus::Blocked)],
            faults: vec![make_watcher_fault()],
            ..SampleFacts::default()
        };

        let ids = facts.list_wait_ids();

        assert_eq!(
            ids,
            [
                "fault:watcher",
                "apv:A1c57b6",
                "DEMO-1:1",
                "sq:1",
                "flag:docs-fix",
                "blocked:w1:build-fix:1",
                "proposal:0a1b",
                "card:DEMO-3",
                "review:DEMO-4",
            ]
        );
    }

    /// Every count is the list's length, so a card that asks a
    /// question while its session is flagged and blocked must be one
    /// row. A second row would make the count differ from what the
    /// user can answer.
    #[test]
    fn list_waits_counts_card_question_once() {
        let facts = SampleFacts {
            cards: vec![make_card(
                "DEMO-1",
                NextStep::AnswerQuestion,
                "Q1",
                "demo-1-impl",
            )],
            questions: vec![make_card_question("DEMO-1", "2026-12-24")],
            session_waits: vec![make_flag("demo-1-impl", "2026-12-24T10:00:00Z")],
            agents: vec![make_agent("demo-1-impl", AgentStatus::Blocked)],
            ..SampleFacts::default()
        };

        let ids = facts.list_wait_ids();

        assert_eq!(ids, ["DEMO-1:1"]);
    }

    /// A flagged session often blocks on a prompt next. The flag and
    /// the blocked pane are one thing to act on, so they must be one
    /// row, or the count is one more than the user can answer.
    #[test]
    fn list_waits_lists_flagged_blocked_pane_once() {
        let facts = SampleFacts {
            session_waits: vec![make_flag("docs-fix", "2026-12-24T10:00:00Z")],
            agents: vec![make_agent("docs-fix", AgentStatus::Blocked)],
            ..SampleFacts::default()
        };

        let ids = facts.list_wait_ids();

        assert_eq!(ids, ["flag:docs-fix"]);
    }

    /// A wait left for more than a day must rise above the day's own
    /// waits, oldest first, or it sinks under each new question. A
    /// fault and an approval still come before it, since an approval
    /// runs out in hours.
    #[test]
    fn list_waits_puts_old_waits_after_approvals() {
        let facts = SampleFacts {
            questions: vec![make_card_question("DEMO-1", "2026-12-24")],
            approvals: vec![make_approval()],
            session_waits: vec![
                make_flag("docs-fix", "2026-12-22T10:00:00Z"),
                make_saved_question("pr-143-review", "2026-12-21T09:00:00Z"),
            ],
            faults: vec![make_watcher_fault()],
            ..SampleFacts::default()
        };

        let ids = facts.list_wait_ids();

        assert_eq!(
            ids,
            [
                "fault:watcher",
                "apv:A1c57b6",
                "sq:1",
                "flag:docs-fix",
                "DEMO-1:1",
            ]
        );
    }

    /// Two first passes can overlap, such as the watcher's and the one
    /// `hub unflag` runs. The later write holds marks read before the
    /// earlier one, so it would save a wait for a session the user
    /// has just unflagged.
    #[test]
    fn update_session_waits_adds_nothing_once_migrated() {
        let state = make_state_folder("waits-late-first-pass");
        let first_pass = WaitUpdate {
            sets_migrated: true,
            ..WaitUpdate::default()
        };
        update_session_waits(&state, first_pass).unwrap();
        let late_first_pass = WaitUpdate {
            added: vec![make_flag("docs-fix", "2026-12-24T10:02:00Z")],
            sets_migrated: true,
            ..WaitUpdate::default()
        };

        let (file, added) = update_session_waits(&state, late_first_pass).unwrap();

        assert!(file.migrated);
        assert!(file.waits.is_empty());
        assert!(added.is_empty());
        fs::remove_dir_all(&state).unwrap();
    }

    /// A blocked session marked on idle too would still show "needs
    /// you" after the user answers and work continues. A working session
    /// marked on working would show it while it still works.
    #[test]
    fn choose_marked_states_follows_status() {
        let cases = [
            (
                "idle",
                AgentStatus::Idle,
                &[AgentStatus::Idle, AgentStatus::Done][..],
            ),
            (
                "working",
                AgentStatus::Working,
                &[AgentStatus::Idle, AgentStatus::Done][..],
            ),
            ("blocked", AgentStatus::Blocked, &[AgentStatus::Blocked][..]),
        ];

        for (case_name, status, expected) in cases {
            assert_eq!(choose_marked_states(status), expected, "{case_name}");
        }
    }
}
