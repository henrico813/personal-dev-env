//! Reads what the board shows into plain values. It goes through the
//! same steps as `run_status`, and the screen draws the values. Read
//! `read_board_reading` first.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use super::card_state::{CardFacts, CardState, PullRequestFact, WorkerFact, derive_card_state};
use super::machine::{self, Gauges};
use super::pull_request_list::{CheckResult, PullRequestLine, read_pull_requests};
use super::seen;
use super::since_events::{self, AwayEvent};
use crate::auto;
use crate::auto::stall;
use crate::decisions::proposal_decisions::list_waiting_proposals;
use crate::decisions::question_numbers::{NumberFile, read_batch};
use crate::decisions::questions::{OpenQuestion, split_open_items};
use crate::decisions::request_match::is_request_from;
use crate::decisions::waits::{
    Fault, ProposalLine, SessionWait, SessionWaitKind, Wait, WaitFacts, list_wait_numbers,
    list_waits, read_pane_lines, read_session_waits, set_gone_sessions,
};
use crate::external::cards::{
    CardBoardCounts, CardError, CardKey, CardList, CardNote, ListedCard, Stage,
};
use crate::external::git::{self, GitError, MergeTreeState, WorktreeLists};
use crate::external::herdr::Agent;
use crate::external::requests::SavedRequest;
use crate::sessions::facts;
use crate::sessions::lifecycle::{self, Lifecycle, describe_why};
use crate::shared::run_folder::RunFolder;
use crate::shared::{HubError, Tools, events, format_span};
use crate::watch;
use crate::watch::faults::{SavedFault, read_fresh_faults};

/// How long a worker counts as working after its status file last
/// changed, even while Herdr shows it idle.
const FRESH_STATUS: SignedDuration = SignedDuration::from_mins(30);

/// The hubs whose waiting sessions WAITING ON YOU shows.
pub enum Hubs {
    /// Every hub Herdr lists now, found among the `herdr-hub.*` folders
    /// in this folder, `~/.local/state`.
    Live(PathBuf),
    /// Only the run in this folder, without Herdr's hub list or the
    /// watch check. The board tests use it.
    Given(PathBuf),
}

/// What WAITING ON YOU shows when no hub runs.
pub(crate) const NO_HUB: &str = "no hub running";

const WATCH_STOPPED: &str = "hub watcher stopped";

/// Everything the board shows, read at one moment.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct BoardReading {
    /// The time of the read, such as `10:42`.
    pub read_at: String,
    /// The day of the read, which question ages count up to.
    pub read_on: Date,
    /// How long the read took.
    pub took: Duration,
    /// The cards `is_on_board` keeps, in the order `Cards::list_cards`
    /// gives.
    pub cards: Vec<CardLine>,
    /// The key of every card `Cards::list_cards` gave, done and dropped
    /// cards included. Only these count when a session name or an
    /// event names a card.
    pub card_keys: BTreeSet<CardKey>,
    /// Every open question, oldest first, as `read_open_questions` gives them.
    pub questions: Vec<OpenQuestion>,
    /// Sessions that wait on the user in their own tabs, by name. Each
    /// is blocked or carries the "needs you" mark, as
    /// `lifecycle::find_tab_wait` tells. A session that waits only on
    /// its card's open question is left out, since `questions` holds
    /// that question.
    pub waiting: Vec<SessionLine>,
    /// Every session, running or parked, by name, for the sessions panel.
    pub sessions: Vec<SessionRow>,
    pub gauges: Gauges,
    /// The reports and `notes.md` lines of running hubs' runs, and of
    /// gone hubs' runs once a board saved a time, newest first.
    pub events: Vec<AwayEvent>,
    /// True when no hub ran at the read, so WAITING ON YOU says `NO_HUB`.
    pub no_hub: bool,
    /// The running hubs' runs, empty with no hub running. The board
    /// shows the first one's facts and y in the clean dialog cleans in
    /// it, and the others add when each session finished.
    pub runs: Vec<PathBuf>,
    /// What `Cards::read_cards` gave for each active and in-review
    /// card, and for each other open card a session, a parked record
    /// or a report names.
    /// The details page reads any other card when it opens, as it does
    /// for every card of a saved read, which leaves these out.
    #[serde(skip)]
    pub notes: BTreeMap<CardKey, CardNote>,
    /// One line per source that could not be read.
    pub problems: Vec<String>,
    /// The open pull requests the `prs` tool last listed, or `None`
    /// without its list.
    pub pull_requests: Option<Vec<PullRequestLine>>,
    /// The active and in-review counts and limits `card board` gave, or
    /// `None` when it failed.
    pub board: Option<CardBoardCounts>,
    /// Every pending approval request, in the request folder's order.
    /// A read saved before this field holds none.
    #[serde(default)]
    pub approvals: Vec<ApprovalLine>,
    /// Everything that waits on the user, in list order, as
    /// `list_waits` gives it. A read saved before this field holds none.
    #[serde(default)]
    pub waits: Vec<Wait>,
    /// The saved session questions the wait list was read from, oldest
    /// first, so the board reply can give their choices.
    #[serde(default)]
    pub session_questions: Vec<SessionWait>,
    /// How the branch of each active and in-review card stands against
    /// its base, for the cards with a worker on this PC. A read saved
    /// before this field holds none.
    #[serde(default)]
    pub base_checks: BTreeMap<CardKey, BaseCheck>,
}

/// How one card's branch stands against its base.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct BaseCheck {
    pub state: MergeTreeState,
    /// The full ID of the base's commit at the check. A rebase wakeup
    /// is handed once for each.
    pub base_commit: String,
}

/// One card and the sessions that work on it.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct CardLine {
    pub key: CardKey,
    pub stage: Stage,
    /// The folder the card is in, such as `DevEnv`.
    pub project: String,
    pub title: String,
    /// The names of running sessions whose card this is.
    pub workers: Vec<String>,
    /// The card's readiness and next step, worked out at the read.
    /// `None` only in a read saved before this field.
    #[serde(default)]
    pub state: Option<CardState>,
}

/// One pending approval request, such as `A0016cd` for `app #20 merge`.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct ApprovalLine {
    /// The short reference `SavedRequest::reference` gives.
    pub reference: String,
    pub id: String,
    /// The repository and `gh pr` action.
    pub summary: String,
    /// The running session that filed it, or `None` when it is gone.
    pub session: Option<String>,
    /// How long until it expires, such as `3h12m`, or `None` when no
    /// time of its last change can be read.
    pub time_left: Option<String>,
}

/// One session that waits on the user, and why.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SessionLine {
    pub name: String,
    /// The words `describe_why` gives, such as `needs you`.
    pub why: String,
    /// The card and its stage, such as `DEMO-KB-001 active`.
    pub card: Option<String>,
}

/// One session and the lifecycle verdict the tidy pass acts on.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SessionRow {
    pub name: String,
    pub state: Lifecycle,
    /// True when Herdr shows the session working, or its status file
    /// changed within `FRESH_STATUS`.
    pub working: bool,
    pub status: Option<WorkerStatus>,
    /// For a kept session, the reason's label, such as `unpushed`.
    /// Otherwise what `describe_why` gives, empty for its `-`.
    pub why: String,
    /// The stage of the session's card, when it has one.
    pub stage: Option<Stage>,
    /// The tokens in the session's context, when OpenCode gave them.
    pub context_tokens: Option<u64>,
}

impl SessionRow {
    /// Makes a row with `why` as `describe_why` gives it. Its `-`, for
    /// nothing to say, becomes an empty why, so the sessions panel shows
    /// the state word instead.
    pub(crate) fn new(
        name: String,
        state: Lifecycle,
        why: String,
        stage: Option<Stage>,
        context_tokens: Option<u64>,
    ) -> SessionRow {
        let why = if why == "-" { String::new() } else { why };
        SessionRow {
            name,
            working: state == Lifecycle::Working,
            status: None,
            state,
            why,
            stage,
            context_tokens,
        }
    }
}

/// The first line of a worker's `status-<name>.md`, which says where its
/// card stands, and how long ago the file changed, such as `12m`.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct WorkerStatus {
    pub line: String,
    pub age: String,
}

/// Reads the cards, sessions and questions once, with one `card list`
/// call. Times print in `time_zone`. With no hub running, the reading
/// still holds the cards, their questions and steps, the pending
/// approvals and the SINCE YOU LEFT events of hubs that are gone.
///
/// # Errors
///
/// `HubError::Herdr` when Herdr cannot list the agents, and
/// `HubError::File` when the runs folder or a run folder file cannot be
/// read. A failed `Cards` or OpenCode read becomes a problem line
/// instead, and so does a request folder that cannot be read.
pub(crate) fn read_board_reading(
    tools: &Tools<'_>,
    hubs: &Hubs,
    time_zone: &TimeZone,
) -> Result<BoardReading, HubError> {
    read_reading_with_cards(tools, hubs, time_zone, None)
}

/// Reads as `read_board_reading` does, on the cards in `listed` when a
/// caller already ran `card list`, such as `hub waiting`. With `None`
/// it lists them itself.
///
/// # Errors
///
/// As `read_board_reading`.
pub(crate) fn read_reading_with_cards(
    tools: &Tools<'_>,
    hubs: &Hubs,
    time_zone: &TimeZone,
    listed: Option<Result<CardList, CardError>>,
) -> Result<BoardReading, HubError> {
    let started = Instant::now();
    let now = Timestamp::now().to_zoned(time_zone.clone());
    let mut problems = Vec::new();
    // The state folder sits in the home folder, so its disk is the one
    // that fills.
    let gauges = machine::read_gauges(tools.state_folder);
    let pull_requests = read_pull_requests(tools.pr_list);
    // A failed `card board` drops only the limits from the headings.
    let board = tools.cards.read_board().ok().map(|board| board.counts);
    let agents = tools.herdr.list_agents()?;
    let (runs, gone) = match hubs {
        Hubs::Given(path) => (vec![RunFolder::open(path)?], Vec::new()),
        Hubs::Live(runs_folder) => {
            let found = watch::find_hub_runs(runs_folder, &agents)?;
            problems.extend(
                found
                    .failures
                    .into_iter()
                    .map(|failure| format!("hubs: {failure}")),
            );
            (found.live, found.gone)
        }
    };
    let mut faults = Vec::new();
    let mut saved_faults = Vec::new();
    // The board tests pass a given run and start no watch.
    if matches!(hubs, Hubs::Live(_)) {
        // The watcher writes `faults.json` once a minute. A fresh file
        // shows its faults even with no hub running, and an old or
        // missing one means the watcher stopped, as a free lock does.
        let file_is_stale = match read_fresh_faults(tools.state_folder, now.timestamp()) {
            Ok(Some(fresh)) => {
                saved_faults = fresh.into_iter().map(make_fault_from_saved).collect();
                false
            }
            Ok(None) => true,
            Err(error) => {
                problems.push(format!("faults: {error}"));
                false
            }
        };
        let lock_is_free = match watch::is_watch_running(tools.state_folder) {
            Ok(is_running) => !is_running,
            Err(error) => {
                problems.push(format!("watch: {error}"));
                false
            }
        };
        let a_hub_runs = !runs.is_empty();
        let watch_stopped = lock_is_free || file_is_stale;
        if a_hub_runs && watch_stopped {
            faults.push(WATCH_STOPPED.to_owned());
        }
        faults.extend(saved_faults.iter().map(|fault| fault.text.clone()));
    }
    let all_runs: Vec<&RunFolder> = runs.iter().chain(&gone).collect();
    // SINCE YOU LEFT also reads the runs of gone hubs, so what a hub did
    // before it ended while the user was away still shows. With no saved
    // time it shows the newest events, which would list hubs that ended
    // long ago, so gone runs wait until a board saves a time.
    let mut away_runs: Vec<&RunFolder> = runs.iter().collect();
    if seen::has_saved_time(tools.state_folder) {
        away_runs.extend(&gone);
    }
    let away_feed = machine::read_feed(&away_runs, time_zone);
    let away_events = since_events::read_events(&away_runs, &away_feed, time_zone)?;
    // One `card list` call serves the questions and the cards, since
    // it is the slowest part of a read on a large board.
    let listed = listed.unwrap_or_else(|| tools.cards.list_cards_and_skipped());
    let questions = match &listed {
        Ok(list) => split_open_items(&list.cards).questions,
        Err(error) => {
            problems.push(format!("questions: {error}"));
            Vec::new()
        }
    };
    let Some(first_run) = runs.first() else {
        let cards = match listed {
            Ok(list) => {
                problems.extend(list.describe_skipped());
                list.cards
            }
            Err(error) => {
                problems.push(format!("cards: {error}"));
                Vec::new()
            }
        };
        let run_stalls =
            add_run_stall_faults(&all_runs, &agents, &cards, &questions, &now, &mut faults);
        let pending = read_pending_requests(tools, now.timestamp(), &mut problems);
        let card_keys = cards.iter().map(|card| card.key.clone()).collect();
        let proposals = read_proposal_lines(tools);
        // No hub runs, so no card has a worker and no request has a
        // card.
        let base_checks = BTreeMap::new();
        let sources = StateSources {
            workers: BTreeMap::new(),
            requests: BTreeMap::new(),
            pull_requests: pull_requests.as_deref(),
            run_stalls,
            base_checks: &base_checks,
            proposal_keys: list_proposal_card_keys(&proposals),
        };
        let mut notes = BTreeMap::new();
        let cards = build_card_lines(tools, cards, sources, &mut notes, &mut problems);
        let reading = BoardReading {
            read_at: format_read_time(time_zone),
            read_on: now.date(),
            took: started.elapsed(),
            cards,
            card_keys,
            questions,
            waiting: Vec::new(),
            sessions: Vec::new(),
            gauges,
            events: away_events,
            no_hub: true,
            runs: Vec::new(),
            notes,
            problems: [faults, problems].concat(),
            pull_requests,
            board,
            approvals: list_approvals(&pending, &agents, now.timestamp()),
            waits: Vec::new(),
            session_questions: Vec::new(),
            base_checks,
        };
        return Ok(add_wait_list(
            tools,
            reading,
            &agents,
            saved_faults,
            proposals,
            now.timestamp(),
        ));
    };
    // Sessions come from Herdr for the whole machine, so one run's facts
    // cover every hub's workers. A worker reports only to its own hub,
    // so a report in any running hub's run counts as reported, and a
    // read in any running hub's run counts as its finish.
    let mut memory = events::load_memory(first_run)?;
    for run in &runs[1..] {
        memory.add_finish_times(events::load_memory(run)?);
    }
    let mut collected = facts::collect_session_facts_with_cards(
        tools,
        first_run,
        &memory,
        now.timestamp(),
        listed,
    )?;
    let mut reported = BTreeSet::new();
    for run in &runs {
        reported.extend(run.list_reported_names()?.any);
    }
    for session in &mut collected.sessions {
        session.reports.ever_reported |= reported.contains(&session.name);
    }
    problems.extend(collected.problems);
    let pending = read_pending_requests(tools, now.timestamp(), &mut problems);
    let mut workers: BTreeMap<CardKey, Vec<WorkerFact>> = BTreeMap::new();
    let mut requests: BTreeMap<CardKey, Vec<SavedRequest>> = BTreeMap::new();
    let mut base_checks: BTreeMap<CardKey, BaseCheck> = BTreeMap::new();
    let mut worktree_lists = WorktreeLists::default();
    let mut waiting = Vec::new();
    let mut sessions = Vec::new();
    for session in &collected.sessions {
        let verdict = lifecycle::decide_lifecycle(session);
        let mut row = SessionRow::new(
            session.name.clone(),
            verdict.state,
            match verdict.state {
                Lifecycle::Kept(reason) => reason.label().to_owned(),
                _ => describe_why(session, &verdict, time_zone),
            },
            session.card.as_ref().map(|card| card.stage),
            session.context_tokens,
        );
        if let Some((line, age)) = read_status_file(&runs, &session.name, now.timestamp()) {
            row.working |= age < FRESH_STATUS;
            row.status = Some(WorkerStatus {
                line,
                age: format_span(age),
            });
        }
        let tab_wait = session.agent.as_ref().and_then(lifecycle::find_tab_wait);
        if let Some(card) = &session.card
            && is_worker(verdict.state)
        {
            workers
                .entry(card.key.clone())
                .or_default()
                .push(WorkerFact {
                    name: session.name.clone(),
                    working: row.working,
                    status_line: row.status.as_ref().map(|status| status.line.clone()),
                    tab_wait,
                });
            // git can read only a worktree on this PC.
            let local_agent = session
                .agent
                .as_ref()
                .filter(|agent| agent.machine.is_none());
            let is_worked_on = matches!(card.stage, Stage::Active | Stage::InReview);
            let is_unchecked = !base_checks.contains_key(&card.key);
            if let Some(agent) = local_agent
                && is_worked_on
                && is_unchecked
            {
                match read_base_check(&mut worktree_lists, agent, &card.key) {
                    Ok(Some(check)) => {
                        base_checks.insert(card.key.clone(), check);
                    }
                    Ok(None) => {}
                    Err(error) => facts::add_problem_once(&mut problems, format!("git: {error}")),
                }
            }
        }
        if let (Some(card), Some(agent)) = (&session.card, &session.agent) {
            let filed = pending
                .iter()
                .filter(|request| is_request_from(agent, &request.source));
            requests
                .entry(card.key.clone())
                .or_default()
                .extend(filed.cloned());
        }
        sessions.push(row);
        if tab_wait.is_some() {
            waiting.push(SessionLine {
                name: session.name.clone(),
                why: describe_why(session, &verdict, time_zone),
                card: session
                    .card
                    .as_ref()
                    .map(|card| format!("{} {}", card.key.as_str(), card.stage.as_str())),
            });
        }
    }
    waiting.sort_by(|left, right| left.name.cmp(&right.name));
    sessions.sort_by(|left, right| left.name.cmp(&right.name));
    let run_stalls = add_run_stall_faults(
        &all_runs,
        &agents,
        &collected.cards,
        &questions,
        &now,
        &mut faults,
    );
    let card_keys = collected
        .cards
        .iter()
        .map(|card| card.key.clone())
        .collect();
    let proposals = read_proposal_lines(tools);
    let sources = StateSources {
        workers,
        requests,
        pull_requests: pull_requests.as_deref(),
        run_stalls,
        base_checks: &base_checks,
        proposal_keys: list_proposal_card_keys(&proposals),
    };
    let mut notes = collected.notes;
    let cards = build_card_lines(tools, collected.cards, sources, &mut notes, &mut problems);
    let reading = BoardReading {
        read_at: format_read_time(time_zone),
        read_on: now.date(),
        took: started.elapsed(),
        cards,
        card_keys,
        questions,
        waiting,
        sessions,
        gauges,
        events: away_events,
        no_hub: false,
        runs: runs.iter().map(|run| run.path().to_owned()).collect(),
        notes,
        problems: [faults, problems].concat(),
        pull_requests,
        board,
        approvals: list_approvals(&pending, &agents, now.timestamp()),
        waits: Vec::new(),
        session_questions: Vec::new(),
        base_checks,
    };
    Ok(add_wait_list(
        tools,
        reading,
        &agents,
        saved_faults,
        proposals,
        now.timestamp(),
    ))
}

/// Makes the wait list's fault from one the watcher saved. The file
/// holds no answer, so the ID picks one, and a fault that names a
/// session is answered with `go` instead.
fn make_fault_from_saved(saved: SavedFault) -> Fault {
    let answer_with = match saved.id.as_str() {
        "fault:orphans" => "hub clean --orphans --dry-run",
        _ => "hub status",
    };
    Fault {
        id: saved.id,
        text: saved.text,
        session: saved.session,
        answer_with: answer_with.to_owned(),
    }
}

/// Reads the waiting proposals once for a board read, as the wait
/// list shows them.
///
/// # Errors
///
/// `HubError::File` when the proposal store cannot be read.
fn read_proposal_lines(tools: &Tools<'_>) -> Result<Vec<ProposalLine>, HubError> {
    let proposals = list_waiting_proposals(tools)?;
    let lines = proposals.into_iter().map(|proposal| ProposalLine {
        id: proposal.id,
        card: proposal.card,
        title: proposal.title,
    });
    Ok(lines.collect())
}

/// Returns the keys of the cards with a waiting proposal. A failed
/// store read gives none, since the wait list's problem line reports it.
fn list_proposal_card_keys(proposals: &Result<Vec<ProposalLine>, HubError>) -> BTreeSet<CardKey> {
    let lines = proposals.as_deref().unwrap_or_default();
    lines.iter().filter_map(|line| line.card.clone()).collect()
}

/// Returns `reading` with its wait list and session questions filled.
/// `saved_faults` are the faults of a fresh `faults.json`. When a file
/// the list needs cannot be read, or `proposals` holds the store's
/// failure, both stay empty and a problem line says why, since a list
/// that left waits out would give a wrong count.
fn add_wait_list(
    tools: &Tools<'_>,
    mut reading: BoardReading,
    agents: &[Agent],
    saved_faults: Vec<Fault>,
    proposals: Result<Vec<ProposalLine>, HubError>,
    now: Timestamp,
) -> BoardReading {
    let listed = proposals.and_then(|proposals| {
        list_board_waits_and_questions(tools, &reading, agents, saved_faults, &proposals, now)
    });
    match listed {
        Ok((waits, session_questions)) => {
            reading.waits = waits;
            reading.session_questions = session_questions;
        }
        Err(error) => reading.problems.push(format!("waits: {error}")),
    }
    reading
}

/// Returns the wait list of `reading` and the saved session questions.
/// It reads the saved session waits and each blocked pane's newest line
/// here, and the Q numbers `hub waiting` saved, giving no new one.
///
/// # Errors
///
/// `HubError::File` when the session waits or the Q numbers cannot be
/// read.
fn list_board_waits_and_questions(
    tools: &Tools<'_>,
    reading: &BoardReading,
    agents: &[Agent],
    saved_faults: Vec<Fault>,
    proposals: &[ProposalLine],
    now: Timestamp,
) -> Result<(Vec<Wait>, Vec<SessionWait>), HubError> {
    let mut session_waits = read_session_waits(tools.state_folder)?.waits;
    set_gone_sessions(tools, &mut session_waits, Some(agents));
    let batch = read_batch(tools.state_folder, NumberFile::Questions)?;
    let numbers = list_wait_numbers(&batch, &reading.questions, &session_waits);
    let pane_lines = read_pane_lines(tools.herdr, agents, &session_waits);
    let watch_stopped = reading
        .problems
        .iter()
        .any(|problem| problem == WATCH_STOPPED);
    let mut faults: Vec<Fault> = watch_stopped
        .then(|| Fault {
            id: "fault:watcher".to_owned(),
            text: WATCH_STOPPED.to_owned(),
            session: None,
            answer_with: "hub watch start".to_owned(),
        })
        .into_iter()
        .collect();
    faults.extend(saved_faults);
    let waits = list_waits(&WaitFacts {
        cards: &reading.cards,
        questions: &reading.questions,
        approvals: &reading.approvals,
        proposals,
        session_waits: &session_waits,
        agents,
        faults: &faults,
        pane_lines: &pane_lines,
        numbers: &numbers,
        now,
    });
    session_waits.retain(|wait| wait.kind == SessionWaitKind::Question);
    Ok((waits, session_waits))
}

/// What the board read gathered about the cards' sessions, pull
/// requests and runs, for `build_card_lines`.
struct StateSources<'a> {
    workers: BTreeMap<CardKey, Vec<WorkerFact>>,
    /// The pending requests each card's running sessions filed.
    requests: BTreeMap<CardKey, Vec<SavedRequest>>,
    pull_requests: Option<&'a [PullRequestLine]>,
    /// Why each card of a stalled auto run waits.
    run_stalls: BTreeMap<CardKey, String>,
    base_checks: &'a BTreeMap<CardKey, BaseCheck>,
    /// The cards with a waiting proposal.
    proposal_keys: BTreeSet<CardKey>,
}

/// Returns how the card's branch stands against its default branch,
/// read in the worktree that holds the agent's folder, else in one
/// whose branch names the card. Returns `None` when the agent's
/// folders give no such worktree. Runs no fetch.
pub(crate) fn read_base_check(
    lists: &mut WorktreeLists,
    agent: &Agent,
    key: &CardKey,
) -> Result<Option<BaseCheck>, GitError> {
    let Some(worktree) = git::find_card_worktree(lists, &agent.folders, key)? else {
        return Ok(None);
    };
    let base_ref = git::find_default_branch(&worktree)?;
    let base_commit = git::read_commit_id(&worktree, &base_ref)?;
    // The commit just read, not the branch name, so a fetch between
    // the two calls cannot pair this state with another commit's ID.
    let state = git::read_merge_tree_state(&worktree, &base_commit)?;
    Ok(Some(BaseCheck { state, base_commit }))
}

/// Returns the cards the board shows, each with the state
/// `derive_card_state` gives it. Runs `card show` for each active and
/// in-review card that `notes` lacks, and adds each note it reads to
/// `notes` and each failure to `problems`.
fn build_card_lines(
    tools: &Tools<'_>,
    cards: Vec<ListedCard>,
    mut sources: StateSources<'_>,
    notes: &mut BTreeMap<CardKey, CardNote>,
    problems: &mut Vec<String>,
) -> Vec<CardLine> {
    let all_keys: BTreeSet<CardKey> = cards.iter().map(|card| card.key.clone()).collect();
    let list_keys_in = |stage: Stage| -> BTreeSet<CardKey> {
        let in_stage = cards.iter().filter(|card| card.stage == stage);
        in_stage.map(|card| card.key.clone()).collect()
    };
    // A dropped card never gets done, so a card that depends on one
    // gets `check_stalled` for the user, not `wait_card`.
    let done_keys = list_keys_in(Stage::Done);
    let dropped_keys = list_keys_in(Stage::Dropped);
    let failed_keys = read_missing_notes(tools, &cards, notes, problems);
    let on_board = cards.into_iter().filter(|card| is_on_board(card.stage));
    on_board
        .map(|card| {
            let workers = sources.workers.remove(&card.key).unwrap_or_default();
            let requests = sources.requests.remove(&card.key).unwrap_or_default();
            let note = notes.get(&card.key);
            let pull_request = find_pull_request(note, sources.pull_requests);
            let state = derive_card_state(&CardFacts {
                listed: &card,
                note,
                note_read_failed: failed_keys.contains(&card.key),
                workers: &workers,
                requests: &requests,
                pull_request: pull_request.as_ref(),
                merge_tree: sources.base_checks.get(&card.key).map(|check| &check.state),
                run_stall: sources.run_stalls.get(&card.key).map(String::as_str),
                has_proposal: sources.proposal_keys.contains(&card.key),
                all_keys: &all_keys,
                done_keys: &done_keys,
                dropped_keys: &dropped_keys,
            });
            CardLine {
                workers: workers.into_iter().map(|worker| worker.name).collect(),
                key: card.key,
                stage: card.stage,
                project: card.project,
                title: card.title,
                state: Some(state),
            }
        })
        .collect()
}

/// Reads the note of each active and in-review card that `notes`
/// lacks, adds it to `notes`, and returns the keys `card` failed on.
/// It reads no todo card's note, since `card list` gives every fact a
/// todo card's state needs and a board can hold hundreds of them.
fn read_missing_notes(
    tools: &Tools<'_>,
    cards: &[ListedCard],
    notes: &mut BTreeMap<CardKey, CardNote>,
    problems: &mut Vec<String>,
) -> BTreeSet<CardKey> {
    let in_work = cards
        .iter()
        .filter(|card| matches!(card.stage, Stage::Active | Stage::InReview));
    let missing: Vec<CardKey> = in_work
        .filter(|card| !notes.contains_key(&card.key))
        .map(|card| card.key.clone())
        .collect();
    let mut failed_keys = BTreeSet::new();
    for (key, note) in missing.iter().zip(tools.cards.read_cards(&missing)) {
        match note {
            Ok(note) => {
                notes.insert(key.clone(), note);
            }
            Err(error) => {
                facts::add_problem_once(problems, format!("cards: {error}"));
                failed_keys.insert(key.clone());
            }
        }
    }
    failed_keys
}

/// Returns the open pull request that decides the card's step, a
/// failing one among its `prs:` links first, else the newest link's.
/// `None` when no link names an open pull request.
fn find_pull_request(
    note: Option<&CardNote>,
    pull_requests: Option<&[PullRequestLine]>,
) -> Option<PullRequestFact> {
    let newest_links = note?.prs.iter().rev();
    let open = pull_requests?;
    let linked: Vec<&PullRequestLine> = newest_links
        .filter_map(|link| open.iter().find(|line| line.is_named_by(link)))
        .collect();
    let failing = linked.iter().find(|line| line.check == CheckResult::Fails);
    let line = failing.or(linked.first())?;
    Some(PullRequestFact {
        number: line.number,
        checks: line.check,
    })
}

/// Returns every pending request. A folder that cannot be read,
/// or files that do not parse, become one `requests:` problem line.
fn read_pending_requests(
    tools: &Tools<'_>,
    now: Timestamp,
    problems: &mut Vec<String>,
) -> Vec<SavedRequest> {
    let saved = match tools.requests.list_saved_requests(now) {
        Ok(saved) => saved,
        Err(error) => {
            facts::add_problem_once(problems, format!("requests: {error}"));
            return Vec::new();
        }
    };
    if saved.bad_files > 0 {
        let line = format!("requests: {} files did not parse", saved.bad_files);
        facts::add_problem_once(problems, line);
    }
    let is_pending = |request: &SavedRequest| request.state == "pending";
    saved.requests.into_iter().filter(is_pending).collect()
}

/// Returns one line per pending request, with the session among
/// `agents` that filed it.
fn list_approvals(pending: &[SavedRequest], agents: &[Agent], now: Timestamp) -> Vec<ApprovalLine> {
    pending
        .iter()
        .map(|request| {
            let mut filers = agents
                .iter()
                .filter(|agent| is_request_from(agent, &request.source));
            ApprovalLine {
                reference: request.reference(),
                id: request.id.clone(),
                summary: request.summary.clone(),
                session: filers.next().map(|agent| agent.name.clone()),
                time_left: request.find_time_left(now).map(format_span),
            }
        })
        .collect()
}

/// One stalled run's fault row, and why each of its cards waits.
struct RunStall {
    row: String,
    waiting: Vec<(CardKey, String)>,
}

/// Adds one row to `faults` per stalled run, such as `auto run 3
/// stalled since 12:52: DEMO-KB-001, not started (0 of 1 cards done)`,
/// or a `stall:` row for a run that cannot be read. Returns why each
/// card of a stalled run waits, such as `not started`.
fn add_run_stall_faults(
    runs: &[&RunFolder],
    agents: &[Agent],
    cards: &[ListedCard],
    questions: &[OpenQuestion],
    now: &Zoned,
    faults: &mut Vec<String>,
) -> BTreeMap<CardKey, String> {
    let mut reasons = BTreeMap::new();
    for run in runs {
        match describe_run_stall(run, agents, cards, questions, now) {
            Ok(Some(stall)) => {
                faults.push(stall.row);
                reasons.extend(stall.waiting);
            }
            Ok(None) => {}
            Err(error) => faults.push(format!("stall: {error}")),
        }
    }
    reasons
}

/// Returns the fault row and waiting cards of one run approved in the
/// last `STALL_ALERT_MAX_AGE`, or `None` while it makes progress or
/// once it has ended.
///
/// # Errors
///
/// `HubError::File` when a file of the run cannot be read.
fn describe_run_stall(
    run: &RunFolder,
    agents: &[Agent],
    cards: &[ListedCard],
    questions: &[OpenQuestion],
    now: &Zoned,
) -> Result<Option<RunStall>, HubError> {
    let Some(approved_text) = run.read_file_if_exists("approved.md")? else {
        return Ok(None);
    };
    let Some(approved) = stall::read_approval_time(&approved_text, now) else {
        return Ok(None);
    };
    if now.timestamp().duration_since(approved.timestamp()) > watch::STALL_ALERT_MAX_AGE {
        return Ok(None);
    }
    let list = auto::read_run_list(&approved_text);
    let memory = events::load_memory(run)?;
    let quiet = stall::find_quiet_run(
        run,
        list.number,
        list.run_keys(),
        approved.timestamp(),
        agents,
        &memory,
        now,
    )?;
    let Some(quiet) = quiet else {
        return Ok(None);
    };
    let stall::Verdict::Stalled(stall) = stall::judge_quiet_run(&quiet, cards, questions) else {
        return Ok(None);
    };
    let name = list.number.map_or_else(
        || "an auto run".to_owned(),
        |number| format!("auto run {number}"),
    );
    Ok(Some(RunStall {
        row: format!("{name} stalled {}", stall.describe(now)),
        waiting: stall.waiting,
    }))
}

/// Tells whether the board shows cards in this stage.
fn is_on_board(stage: Stage) -> bool {
    matches!(
        stage,
        Stage::Draft | Stage::Todo | Stage::Active | Stage::InReview | Stage::Blocked
    )
}

/// Returns the first line of the newest `status-<name>.md` in `runs`,
/// and how long before `now` it changed. A file that cannot be read
/// counts as missing.
fn read_status_file(
    runs: &[RunFolder],
    name: &str,
    now: Timestamp,
) -> Option<(String, SignedDuration)> {
    let file_name = format!("status-{name}.md");
    let (modified, path) = runs
        .iter()
        .filter_map(|run| {
            let path = run.path().join(&file_name);
            let modified = path.metadata().and_then(|metadata| metadata.modified());
            Some((modified.ok()?, path))
        })
        .max()?;
    let text = fs::read_to_string(path).ok()?;
    let line = text.lines().next().unwrap_or_default().trim().to_owned();
    let modified = Timestamp::try_from(modified).ok()?;
    Some((line, now.duration_since(modified)))
}

/// Returns the time now in `time_zone`, such as `10:42`.
fn format_read_time(time_zone: &TimeZone) -> String {
    Timestamp::now()
        .to_zoned(time_zone.clone())
        .strftime("%H:%M")
        .to_string()
}

/// Returns true when a session in `state` counts as working on its
/// card. A parked session does not, nor one waiting to be closed or
/// parked, so the details page never names either as a worker.
fn is_worker(state: Lifecycle) -> bool {
    match state {
        Lifecycle::Working
        | Lifecycle::WaitsOnHub
        | Lifecycle::WaitsOnUser
        | Lifecycle::Kept(_) => true,
        Lifecycle::ToClose | Lifecycle::ToPark | Lifecycle::Parked => false,
    }
}
