//! Does the work of `hub next`. It waits until something needs the hub
//! and prints one line. Read `run_next`, then `check_for_news`.
//! `choose_news` is pure and holds the order of the news lines.
//! `run_minute_pass` is the slow part, at most once a minute, which
//! reads the `card board` counts and finds finished sessions and the
//! cards a merge left open. It never closes or parks a session, which
//! only `run_clean` and `run_park` do. The one session it starts is an
//! old hub's session review, once that hub's tab has closed, and only
//! with `--start-reviews`.

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use jiff::{SignedDuration, Timestamp, Zoned};
use serde_json::json;

use crate::external::cards::{CardBoardCounts, ListedCard};
use crate::external::git::MergeTreeState;
use crate::external::herdr::{Agent, AgentStatus};
use crate::external::programs::SessionRef;
use crate::messages::queue::{self, SendOutcome};
use crate::messages::timed;
use crate::sessions::context::{HANDOFF_TOKENS, format_tokens};
use crate::sessions::facts::{self, CollectedFacts};
use crate::sessions::hub_line::{HubLine, read_hub_line};
use crate::sessions::hub_names;
use crate::sessions::lifecycle::{Lifecycle, decide_lifecycle};
use crate::sessions::session_review::{self, ReviewStart};
use crate::sessions::tidy;
use crate::shared::Outcome;
use crate::shared::events::{self, Event, EventKind, Memory};
use crate::shared::run_folder::{
    FinishedSession, MergeWait, MinuteMark, RecordedHub, ReportFile, RunFolder,
};
use crate::shared::wakeups::Wakeup;
use crate::shared::{HubError, Tools};

/// A report younger than this may still be half written by hand, so
/// `hub next` waits for it.
const MIN_REPORT_AGE: Duration = Duration::from_secs(2);

/// The least time between two minute passes. Each pass calls `card` on
/// the network drive, git in many worktrees and the database once per
/// worker, which is too slow for every 5-second check.
const MINUTE_PASS_GAP: SignedDuration = SignedDuration::from_secs(60);

/// How long `hub next` waits and how it prints.
pub struct NextOptions {
    /// `None` waits until news comes. Zero runs one check.
    pub timeout: Option<Duration>,
    /// The wait between checks, from `HUB_POLL_SECONDS`.
    pub poll: Duration,
    pub json: bool,
    /// This process's ID, written to `.watcher-pid`.
    pub process_id: u32,
    /// The folder an old hub's session review starts in.
    pub cwd: PathBuf,
    /// Starts old hubs' session reviews, from `--start-reviews`. Off by
    /// default, since the user wants reviews only on the runs they pick.
    pub start_reviews: bool,
}

/// The one line `hub next` prints.
#[derive(Debug, PartialEq, Eq)]
enum News {
    Report {
        name: String,
        mtime_ns: u64,
        /// Set when the watch found this report waited 10 minutes
        /// with no `hub next` line.
        missed: bool,
    },
    Blocked {
        name: String,
        state_seq: u64,
    },
    /// The watch's one prod for the report NAME owes since `since` went
    /// unanswered.
    ProdUnanswered {
        name: String,
        since: Timestamp,
    },
    /// A change a scan found and handed to this run, with the ID
    /// its `wakeup_told` event names.
    Wakeup {
        id: String,
        wakeup: Wakeup,
    },
    NotSent {
        name: String,
        reason: String,
    },
    Unsure {
        name: String,
        reason: String,
    },
    /// A timed message held for `sessions` sessions in a check.
    Timed {
        id: String,
        file: PathBuf,
        sessions: usize,
    },
    HubHandOff {
        session: SessionRef,
        tokens: u64,
    },
    BoardOver(CardBoardCounts),
    /// Sessions that became `state` for the same `why`.
    Finished {
        state: String,
        names: Vec<String>,
        why: String,
    },
    /// A card that `card merged` left open, with what holds it.
    CardOpen(MergeWait),
    /// What this check did about an old hub's session review.
    Review(ReviewStart),
    /// An older hub of the run that no `handoff` event names, which
    /// the running hub `hub` has not heard of yet.
    UnadoptedHub {
        old: String,
        hub: String,
    },
    /// A newer `run_next` process claimed the watcher, printed as `replaced`.
    Superseded,
    Timeout,
}

/// What one check found, for `choose_news`.
struct NewsFacts<'a> {
    /// The held message that was not sent or is unsure, if any.
    outcome: Option<&'a SendOutcome>,
    /// The old hub's session review this check started or failed to
    /// start, if any.
    review: Option<&'a ReviewStart>,
    reports: &'a [ReportFile],
    agents: &'a [Agent],
    memory: &'a Memory,
    hub: &'a HubLine,
    /// Read only when the minute pass ran in this check.
    board: Option<&'a CardBoardCounts>,
    /// From the last minute pass, kept until each is listed.
    finished: &'a [FinishedSession],
    /// From the last minute pass, kept until each is printed.
    merge_waits: &'a [MergeWait],
}

/// Claims the watcher and records the hub that runs it, takes the
/// watcher lock, then checks every `poll` until news comes or `timeout`
/// runs out. The news's event is
/// recorded before the line prints. A process killed between recording
/// the event and printing the line loses the line. Printing the line
/// first could instead wake the hub twice for one report.
pub fn run_next(
    tools: &Tools<'_>,
    run: &RunFolder,
    options: &NextOptions,
) -> Result<Outcome, HubError> {
    run.claim_watcher(options.process_id)?;
    let recorded = RecordedHub {
        session_id: tools.own_session.map(|own| own.id.clone()),
        program: tools.own_session.map(|own| own.program.to_saved_name()),
        pane_id: tools.own_pane.map(str::to_owned),
    };
    run.record_hub(&recorded)?;
    // Waits until the older watcher sees the claim and exits.
    let _lock = run.take_watcher_lock()?;
    let started = Instant::now();
    loop {
        if run.is_superseded(options.process_id)? {
            return Ok(make_outcome(
                &News::Superseded,
                &HubLine::default(),
                options.json,
            ));
        }
        let now = Zoned::now();
        let hub = read_hub_line(tools);
        if let Some(news) = check_for_news(tools, run, &hub, options, &now)? {
            // A newer watcher that took over during the check finds this
            // news again, so this one records nothing.
            if run.is_superseded(options.process_id)? {
                return Ok(make_outcome(&News::Superseded, &hub, options.json));
            }
            if let Some(kind) = record_news(&news) {
                let event = Event {
                    at: now.timestamp(),
                    kind,
                };
                events::append_event(run, &event)?;
            }
            return Ok(make_outcome(&news, &hub, options.json));
        }
        if options
            .timeout
            .is_some_and(|timeout| started.elapsed() >= timeout)
        {
            return Ok(make_outcome(&News::Timeout, &hub, options.json));
        }
        thread::sleep(options.poll);
    }
}

/// Runs one check. Holds the timed messages that are due, runs the
/// minute pass when it is due, starts an old hub's session review when
/// one is due and reviews are on, delivers held messages and returns
/// the news to print, if any. Records nothing about the news itself,
/// since `run_next` does that before printing.
fn check_for_news(
    tools: &Tools<'_>,
    run: &RunFolder,
    hub: &HubLine,
    options: &NextOptions,
    now: &Zoned,
) -> Result<Option<News>, HubError> {
    let mut agents = tools.herdr.list_agents()?;
    agents.retain(|agent| Some(agent.pane_id.as_str()) != tools.own_pane);
    timed::hold_due_messages(tools.cards, run, &agents, now)?;
    // Read after the holds, so a timed message held in this check can
    // print its line in this check.
    let mut memory = events::load_memory(run)?;
    drop_answered_prods(run, &mut memory)?;
    // Delivery comes last, since an error after it would lose its
    // not-sent or unsure line.
    let reports = run.list_reports(now)?;
    let mut mark = run.read_minute_mark()?;
    let mut board = None;
    if is_minute_pass_due(&agents, &memory, mark.as_ref(), now) {
        board = run_minute_pass(tools, run, &agents, &memory, now)?;
        mark = run.read_minute_mark()?;
    }
    let review = if options.start_reviews {
        session_review::start_due_review(tools, run, &memory, &agents, &options.cwd, now)?
    } else {
        None
    };
    let outcome = queue::deliver_held_messages(tools, run, &agents, now)?;
    Ok(choose_news(&NewsFacts {
        outcome: outcome.as_ref(),
        review: review.as_ref(),
        reports: &reports,
        agents: &agents,
        memory: &memory,
        hub,
        board: board.as_ref(),
        finished: mark.as_ref().map_or(&[], |mark| &mark.finished),
        merge_waits: mark.as_ref().map_or(&[], |mark| &mark.merge_waits),
    }))
}

/// Drops each unanswered prod whose worker has reported since. A report
/// at or after the owed time answers the prod, the same rule as
/// `find_owed_since` in the watch, so the two agree on what is owed.
fn drop_answered_prods(run: &RunFolder, memory: &mut Memory) -> Result<(), HubError> {
    let mut answered = Vec::new();
    for (name, since) in &memory.unanswered {
        let reported = run.find_newest_report_time(name)?;
        if reported.is_some_and(|reported| reported >= SystemTime::from(*since)) {
            answered.push(name.clone());
        }
    }
    for name in answered {
        memory.unanswered.remove(&name);
    }
    Ok(())
}

/// Tells whether the minute pass should run. It runs at most once a
/// minute, and only after an agent's state changed or the hub read a
/// report since the last one. With no mark, it runs.
fn is_minute_pass_due(
    agents: &[Agent],
    memory: &Memory,
    last: Option<&MinuteMark>,
    now: &Zoned,
) -> bool {
    let Some(last) = last else {
        return true;
    };
    if now.timestamp().duration_since(last.at) < MINUTE_PASS_GAP {
        return false;
    }
    let state_changed = agents
        .iter()
        .any(|agent| last.state_seqs.get(&agent.name) != Some(&agent.state_seq));
    state_changed || memory.read_count != last.read_count
}

/// Reads the `card board` counts and finds the finished sessions and
/// the cards a merge left open. Records whether the counts are over
/// their limit on the run's first pass, and `board_under` when they
/// fell back within it. Saves the minute mark with the finished
/// sessions and those cards. Returns the counts when `card board`
/// answered and the run's memory already held their state.
fn run_minute_pass(
    tools: &Tools<'_>,
    run: &RunFolder,
    agents: &[Agent],
    memory: &Memory,
    now: &Zoned,
) -> Result<Option<CardBoardCounts>, HubError> {
    // A `card` failure skips the counts, as `run_status` shows it.
    let mut board = tools.cards.read_board().ok().map(|board| board.counts);
    if let Some(counts) = &board {
        let is_over = counts.is_over();
        if !memory.board_known || (memory.board_over && !is_over) {
            record_board_state(run, counts, is_over, now)?;
        }
        // Counts already over their limit when the run started are not a
        // crossing, so the first pass prints no board line.
        if !memory.board_known {
            board = None;
        }
    }
    let collected = facts::collect_session_facts(tools, run, memory, now.timestamp())?;
    let finished = find_finished_sessions(&collected);
    forget_left_sessions(run, &finished, memory, now)?;
    run.write_minute_mark(&MinuteMark {
        at: now.timestamp(),
        state_seqs: agents
            .iter()
            .map(|agent| (agent.name.clone(), agent.state_seq))
            .collect(),
        read_count: memory.read_count,
        finished,
        merge_waits: find_merge_waits(&collected.cards),
    })?;
    Ok(board)
}

/// Returns each card a merge left open, with what holds it, in the
/// order `Cards::list_cards` gives.
fn find_merge_waits(cards: &[ListedCard]) -> Vec<MergeWait> {
    cards
        .iter()
        .filter_map(|card| {
            Some(MergeWait {
                card: card.key.clone(),
                why: card.merge_wait.clone()?,
            })
        })
        .collect()
}

/// Records `board_over` or `board_under` with the `card board` counts.
fn record_board_state(
    run: &RunFolder,
    counts: &CardBoardCounts,
    is_over: bool,
    now: &Zoned,
) -> Result<(), HubError> {
    let counts = counts.clone();
    let kind = if is_over {
        EventKind::BoardOver { counts }
    } else {
        EventKind::BoardUnder { counts }
    };
    let event = Event {
        at: now.timestamp(),
        kind,
    };
    events::append_event(run, &event)
}

/// Returns each `to-close` and `to-park` session with why, as
/// `run_clean` prints it.
fn find_finished_sessions(collected: &CollectedFacts) -> Vec<FinishedSession> {
    collected
        .sessions
        .iter()
        .filter_map(|facts| {
            let verdict = decide_lifecycle(facts);
            let why = match (verdict.state, &facts.card) {
                (Lifecycle::ToClose, _) => tidy::describe_close_why(facts, &verdict),
                (Lifecycle::ToPark, Some(card)) => format!("{} in-review", card.key.as_str()),
                _ => return None,
            };
            Some(FinishedSession {
                name: facts.name.clone(),
                state: verdict.state.word().to_owned(),
                why,
            })
        })
        .collect()
}

/// Logs the listed sessions that left the state they were listed in,
/// so each is listed again if it comes back to that state.
fn forget_left_sessions(
    run: &RunFolder,
    finished: &[FinishedSession],
    memory: &Memory,
    now: &Zoned,
) -> Result<(), HubError> {
    let names: Vec<String> = memory
        .listed
        .iter()
        .filter(|(name, state)| {
            !finished
                .iter()
                .any(|session| &session.name == *name && &session.state == *state)
        })
        .map(|(name, _)| name.clone())
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    let left = Event {
        at: now.timestamp(),
        kind: EventKind::Unlisted { names },
    };
    events::append_event(run, &left)
}

/// Picks the most urgent news in a fixed order, or `None` when nothing
/// is new. A message that was not sent or is unsure comes first, since
/// nothing prints it again. Then come an old hub's review start,
/// reports, blocked states, the oldest wakeup a scan handed over,
/// unanswered prods, timed messages held, the
/// hub's own handoff, the `card board` counts crossing their limit,
/// finished sessions not listed yet, cards a merge left open for a
/// reason not printed yet and older hubs left without a handoff.
fn choose_news(facts: &NewsFacts<'_>) -> Option<News> {
    match facts.outcome {
        Some(SendOutcome::NotSent { name, reason }) => {
            return Some(News::NotSent {
                name: name.clone(),
                reason: reason.clone(),
            });
        }
        Some(SendOutcome::Unsure { name, reason, .. }) => {
            return Some(News::Unsure {
                name: name.clone(),
                reason: reason.clone(),
            });
        }
        Some(SendOutcome::Delivered) | None => {}
    }
    if let Some(review) = facts.review {
        return Some(News::Review(review.clone()));
    }
    if let Some(report) = find_unannounced_reports(facts.reports, facts.memory).first() {
        return Some(News::Report {
            name: report.name.clone(),
            mtime_ns: report.mtime_ns,
            missed: facts.memory.missed.get(&report.name) == Some(&report.mtime_ns),
        });
    }
    if let Some(agent) = find_new_blocked_states(facts.agents, facts.memory).first() {
        return Some(News::Blocked {
            name: agent.name.clone(),
            state_seq: agent.state_seq,
        });
    }
    if let Some((id, wakeup)) = facts.memory.untold_wakeups.first() {
        return Some(News::Wakeup {
            id: id.clone(),
            wakeup: wakeup.clone(),
        });
    }
    let memory = facts.memory;
    let unanswered = memory
        .unanswered
        .iter()
        .find(|(name, since)| memory.unanswered_told.get(*name) != Some(*since));
    if let Some((name, since)) = unanswered {
        return Some(News::ProdUnanswered {
            name: name.clone(),
            since: *since,
        });
    }
    if let Some((id, untold)) = facts.memory.timed_untold.first_key_value() {
        return Some(News::Timed {
            id: id.clone(),
            file: untold.file.clone(),
            sessions: untold.sessions,
        });
    }
    if let (Some(session), Some(tokens)) = (&facts.hub.session, facts.hub.context_tokens)
        && tokens >= HANDOFF_TOKENS
        && !facts.memory.hub_context_told.contains(session)
    {
        return Some(News::HubHandOff {
            session: session.clone(),
            tokens,
        });
    }
    if let Some(board) = facts.board
        && board.is_over()
        && !facts.memory.board_over
    {
        return Some(News::BoardOver(board.clone()));
    }
    if let Some(news) = find_unlisted_finished(facts.finished, facts.memory) {
        return Some(news);
    }
    if let Some(wait) = facts
        .merge_waits
        .iter()
        .find(|wait| facts.memory.merge_wait_told.get(&wait.card) != Some(&wait.why))
    {
        return Some(News::CardOpen(wait.clone()));
    }
    let own = facts.hub.name.as_deref()?;
    let handed_off_sessions = &facts.memory.handed_off_sessions;
    facts
        .agents
        .iter()
        .find(|agent| {
            hub_names::is_unadopted_hub(
                own,
                &agent.name,
                agent.session_id.as_deref(),
                handed_off_sessions,
            ) && !facts
                .memory
                .unadopted_seen
                .contains(&(own.to_owned(), agent.name.clone()))
        })
        .map(|agent| News::UnadoptedHub {
            old: agent.name.clone(),
            hub: own.to_owned(),
        })
}

/// Returns the first finished session not yet listed in its state,
/// with every other such session of the same state and why. Each later
/// check lists the next group.
fn find_unlisted_finished(finished: &[FinishedSession], memory: &Memory) -> Option<News> {
    let unlisted: Vec<&FinishedSession> = finished
        .iter()
        .filter(|session| memory.listed.get(&session.name) != Some(&session.state))
        .collect();
    let first = unlisted.first()?;
    let names = unlisted
        .iter()
        .filter(|session| session.state == first.state && session.why == first.why)
        .map(|session| session.name.clone())
        .collect();
    Some(News::Finished {
        state: first.state.clone(),
        names,
        why: first.why.clone(),
    })
}

/// Returns reports at least 2 seconds old whose current version was
/// not announced.
fn find_unannounced_reports<'a>(reports: &'a [ReportFile], memory: &Memory) -> Vec<&'a ReportFile> {
    reports
        .iter()
        .filter(|report| report.age >= MIN_REPORT_AGE)
        .filter(|report| memory.announced.get(&report.name) != Some(&report.mtime_ns))
        .collect()
}

/// Returns blocked agents whose state change was not printed yet.
fn find_new_blocked_states<'a>(agents: &'a [Agent], memory: &Memory) -> Vec<&'a Agent> {
    agents
        .iter()
        .filter(|agent| agent.status == AgentStatus::Blocked)
        .filter(|agent| memory.blocked_seen.get(&agent.name) != Some(&agent.state_seq))
        .collect()
}

/// Returns the event that records this news, or `None` for news that
/// needs no memory. A not-sent or unsure message was recorded when it
/// was delivered.
fn record_news(news: &News) -> Option<EventKind> {
    match news {
        News::Report { name, mtime_ns, .. } => Some(EventKind::Announced {
            name: name.clone(),
            mtime_ns: *mtime_ns,
        }),
        News::Blocked { name, state_seq } => Some(EventKind::BlockedSeen {
            name: name.clone(),
            state_seq: *state_seq,
        }),
        News::ProdUnanswered { name, since } => Some(EventKind::UnansweredTold {
            name: name.clone(),
            since: *since,
        }),
        News::Wakeup { id, .. } => Some(EventKind::WakeupTold { id: id.clone() }),
        News::Timed { id, .. } => Some(EventKind::TimedTold { id: id.clone() }),
        News::HubHandOff { session, .. } => Some(EventKind::HubContextTold {
            session: session.id.clone(),
            program: Some(session.program.to_saved_name()),
        }),
        News::BoardOver(counts) => Some(EventKind::BoardOver {
            counts: counts.clone(),
        }),
        News::Finished { state, names, .. } => Some(EventKind::Listed {
            state: state.clone(),
            names: names.clone(),
        }),
        News::CardOpen(wait) => Some(EventKind::MergeWaitTold {
            card: wait.card.clone(),
            why: wait.why.clone(),
        }),
        News::Review(ReviewStart::Started { old, reviewer }) => Some(EventKind::ReviewStarted {
            old: old.clone(),
            reviewer: reviewer.clone(),
        }),
        News::Review(ReviewStart::Failed { old, reason, .. }) => Some(EventKind::ReviewFailed {
            old: old.clone(),
            reason: events::cut_reason(reason),
        }),
        News::UnadoptedHub { old, hub } => Some(EventKind::UnadoptedHubSeen {
            old: old.clone(),
            hub: hub.clone(),
        }),
        News::NotSent { .. } | News::Unsure { .. } | News::Superseded | News::Timeout => None,
    }
}

/// Returns the line to print, as text or as JSON. A hub pane with no
/// name adds a second text line, or a `hub_warning` in the JSON.
fn make_outcome(news: &News, hub: &HubLine, json: bool) -> Outcome {
    let warning = hub.format_pane_warning();
    if json {
        return Outcome::from_line(format_news_json(
            news,
            hub.context_tokens,
            warning.as_deref(),
        ));
    }
    Outcome {
        lines: [format_news_line(news, hub.context_tokens)]
            .into_iter()
            .chain(warning)
            .collect(),
    }
}

/// Writes news as one line. Most lines end with the hub's own context,
/// such as `report docs-fix (hub 131k)`. A finished line ends with what
/// the hub should do, such as
/// `to-close demo-kb-001-impl: DEMO-KB-001 done; run hub clean`.
fn format_news_line(news: &News, hub_tokens: Option<u64>) -> String {
    let hub = format!("(hub {})", format_tokens(hub_tokens));
    match news {
        News::Report {
            name, missed: true, ..
        } => format!("missed report {name} {hub}"),
        News::Report { name, .. } => format!("report {name} {hub}"),
        News::Blocked { name, .. } => format!("blocked {name} {hub}"),
        News::ProdUnanswered { name, .. } => format!("no report from {name} after a prod {hub}"),
        News::Wakeup { wakeup, .. } => format!("{} {hub}", format_wakeup_line(wakeup)),
        News::Timed { file, sessions, .. } => {
            let sessions = match sessions {
                1 => "1 session".to_owned(),
                count => format!("{count} sessions"),
            };
            format!("timed message to {sessions}: {} {hub}", file.display())
        }
        News::NotSent { name, reason } => format!("not sent {name}: {reason} {hub}"),
        News::Unsure { name, reason } => format!("unsure {name}: {reason} {hub}"),
        News::HubHandOff { tokens, .. } => {
            format!("hand off now: hub at {}", format_tokens(Some(*tokens)))
        }
        News::BoardOver(counts) => format!("board over its limit: {counts} {hub}"),
        News::Finished { state, names, why } => {
            format!("{state} {}: {why}; run hub clean", names.join(", "))
        }
        News::CardOpen(wait) => format!(
            "card open after merge {}: {} {hub}",
            wait.card.as_str(),
            wait.why
        ),
        News::Review(ReviewStart::Started { reviewer, .. }) => {
            format!("review started {reviewer} {hub}")
        }
        News::Review(ReviewStart::Failed {
            old,
            review,
            reason,
        }) => format!(
            "review not started for {old}: {reason}; start it from {} with herdr-handoff {hub}",
            review.display()
        ),
        News::UnadoptedHub { old, .. } => {
            format!("no hub handoff for {old} -> hub adopt {old} {hub}")
        }
        News::Superseded => "replaced by a newer hub next".to_owned(),
        News::Timeout => format!("timeout {hub}"),
    }
}

/// Writes a handed wakeup as the start of its line, such as
/// `pr check failed DEMO-12 PR #498`,
/// `request finished A0016cd declined: merge #20, demo/app`,
/// `capacity available: 2 of 3 active, 4 ready` or
/// `rebase needed DEMO-12: behind by 3`.
fn format_wakeup_line(wakeup: &Wakeup) -> String {
    match wakeup {
        Wakeup::PrCheckFailed { card, pr, .. } => format!("pr check failed {card} PR #{pr}"),
        Wakeup::RequestFinished {
            ref_id,
            state,
            summary,
        } => format!("request finished {ref_id} {state}: {summary}"),
        Wakeup::CapacityAvailable {
            active,
            limit,
            ready_todo,
        } => format!("capacity available: {active} of {limit} active, {ready_todo} ready"),
        Wakeup::RebaseNeeded { card, state, .. } => {
            format!("rebase needed {card}: {}", format_rebase_detail(state))
        }
    }
}

/// Returns the words after the card in a rebase line, `behind by 3`
/// or `conflict (2 files)`. The count tells the hub how far the base
/// moved, which the board's `behind` leaves out.
fn format_rebase_detail(state: &MergeTreeState) -> String {
    match state {
        MergeTreeState::CleanBehind { commits } => format!("behind by {commits}"),
        _ => state.format_words().unwrap_or_default(),
    }
}

/// Returns a handed wakeup's JSON word, name and detail, such as
/// `pr_check_failed`, `DEMO-12` and `demo/app#498`.
fn describe_wakeup(wakeup: &Wakeup) -> (&'static str, Option<String>, Option<String>) {
    match wakeup {
        Wakeup::PrCheckFailed { card, repo, pr } => (
            "pr_check_failed",
            Some(card.clone()),
            Some(format!("{repo}#{pr}")),
        ),
        Wakeup::RequestFinished {
            ref_id,
            state,
            summary,
        } => (
            "request_finished",
            Some(ref_id.clone()),
            Some(format!("{state}: {summary}")),
        ),
        Wakeup::CapacityAvailable {
            active,
            limit,
            ready_todo,
        } => (
            "capacity_available",
            None,
            Some(format!("{active} of {limit} active, {ready_todo} ready")),
        ),
        Wakeup::RebaseNeeded { card, state, .. } => (
            "rebase_needed",
            Some(card.clone()),
            Some(format_rebase_detail(state)),
        ),
    }
}

/// Writes news as one JSON object with the same facts, such as
/// `{"news":"report","name":"docs-fix","detail":null,"hub_context_tokens":131204,"hub_warning":null}`.
fn format_news_json(news: &News, hub_tokens: Option<u64>, hub_warning: Option<&str>) -> String {
    let (word, name, detail) = match news {
        News::Report {
            name, missed: true, ..
        } => ("missed_report", Some(name.clone()), None),
        News::Report { name, .. } => ("report", Some(name.clone()), None),
        News::Blocked { name, .. } => ("blocked", Some(name.clone()), None),
        News::ProdUnanswered { name, .. } => ("prod_unanswered", Some(name.clone()), None),
        News::Wakeup { wakeup, .. } => describe_wakeup(wakeup),
        News::Timed { file, .. } => ("timed_message", None, Some(file.display().to_string())),
        News::NotSent { name, reason } => ("not_sent", Some(name.clone()), Some(reason.clone())),
        News::Unsure { name, reason } => ("unsure", Some(name.clone()), Some(reason.clone())),
        News::HubHandOff { .. } => ("hand_off", None, None),
        News::BoardOver(counts) => ("board_over", None, Some(counts.to_string())),
        News::Finished { state, names, why } => {
            (state.as_str(), Some(names.join(", ")), Some(why.clone()))
        }
        News::CardOpen(wait) => (
            "card_open_after_merge",
            Some(wait.card.as_str().to_owned()),
            Some(wait.why.clone()),
        ),
        News::Review(ReviewStart::Started { reviewer, .. }) => {
            ("review_started", Some(reviewer.clone()), None)
        }
        News::Review(ReviewStart::Failed {
            old,
            review,
            reason,
        }) => (
            "review_failed",
            Some(old.clone()),
            Some(format!("{reason}; start it from {}", review.display())),
        ),
        News::UnadoptedHub { old, .. } => ("unadopted_hub", Some(old.clone()), None),
        News::Superseded => ("replaced", None, None),
        News::Timeout => ("timeout", None, None),
    };
    json!({
        // A state such as `to-park` prints as the word `to_park`.
        "news": word.replace('-', "_"),
        "name": name,
        "detail": detail,
        "hub_context_tokens": hub_tokens,
        "hub_warning": hub_warning,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::sessions::test_values::make_agent;

    /// A report announced again on every restart costs the hub a turn
    /// each time, and one rewritten after it was announced must wake the
    /// hub again or the hub never reads the new version. A report
    /// younger than 2 seconds may be half written by hand.
    #[test]
    fn find_unannounced_reports_follows_age_and_memory() {
        let memory = Memory {
            announced: [("docs-fix".to_owned(), 100)].into(),
            ..Memory::default()
        };
        let make_report_file = |mtime_ns, seconds| ReportFile {
            name: "docs-fix".to_owned(),
            mtime_ns,
            age: Duration::from_secs(seconds),
        };
        let cases = [
            ("announced-same-version", make_report_file(100, 60), false),
            ("rewritten-after-announce", make_report_file(200, 60), true),
            ("younger-than-two-seconds", make_report_file(200, 1), false),
            ("two-seconds-old", make_report_file(200, 2), true),
        ];

        for (case_name, report, expected) in cases {
            let reports = [report];

            let found = find_unannounced_reports(&reports, &memory);

            assert_eq!(!found.is_empty(), expected, "{case_name}");
        }
    }

    /// The minute pass reads the cards, runs git in many worktrees and
    /// asks the database about every worker. Run on every check, it
    /// slows each check down. Skipped after a state change or a read,
    /// it leaves finished tabs open. With no mark, as after the first
    /// start, it runs.
    #[test]
    fn is_minute_pass_due_follows_mark() {
        struct Case {
            name: &'static str,
            mark: Option<MinuteMark>,
            read_count: usize,
            due: bool,
        }
        let now: Zoned = "2026-11-11T22:14:00+00:00[UTC]".parse().unwrap();
        let make_mark = |at: &str, state_seq: u64| MinuteMark {
            at: at.parse().unwrap(),
            state_seqs: [("docs-fix".to_owned(), state_seq)].into(),
            read_count: 3,
            finished: Vec::new(),
            merge_waits: Vec::new(),
        };
        let cases = [
            Case {
                name: "no-mark",
                mark: None,
                read_count: 3,
                due: true,
            },
            Case {
                name: "state-changed-within-minute",
                mark: Some(make_mark("2026-11-11T22:13:30Z", 0)),
                read_count: 3,
                due: false,
            },
            Case {
                name: "nothing-changed",
                mark: Some(make_mark("2026-11-11T22:12:00Z", 1)),
                read_count: 3,
                due: false,
            },
            Case {
                name: "state-changed",
                mark: Some(make_mark("2026-11-11T22:12:00Z", 0)),
                read_count: 3,
                due: true,
            },
            Case {
                name: "report-read",
                mark: Some(make_mark("2026-11-11T22:12:00Z", 1)),
                read_count: 4,
                due: true,
            },
        ];
        let agents = [make_agent("docs-fix", AgentStatus::Idle)];

        for case in cases {
            let memory = Memory {
                read_count: case.read_count,
                ..Memory::default()
            };

            let due = is_minute_pass_due(&agents, &memory, case.mark.as_ref(), &now);

            assert_eq!(due, case.due, "{}", case.name);
        }
    }

    /// A message that was not sent is no longer held, so if a
    /// report or a blocked state wins the line instead, nothing ever
    /// tells the hub and the message is silently lost.
    #[test]
    fn choose_news_puts_send_problems_first() {
        let outcome = SendOutcome::NotSent {
            name: "docs-fix".to_owned(),
            reason: "the session is gone".to_owned(),
        };
        let reports = [ReportFile {
            name: "notes-fix".to_owned(),
            mtime_ns: 100,
            age: Duration::from_secs(60),
        }];
        let agents = [make_agent("demo-kb-009-auto", AgentStatus::Blocked)];
        let memory = Memory::default();
        let hub = HubLine::default();
        let facts = NewsFacts {
            outcome: Some(&outcome),
            review: None,
            reports: &reports,
            agents: &agents,
            memory: &memory,
            hub: &hub,
            board: None,
            finished: &[],
            merge_waits: &[],
        };

        let news = choose_news(&facts);

        assert_eq!(
            news,
            Some(News::NotSent {
                name: "docs-fix".to_owned(),
                reason: "the session is gone".to_owned(),
            })
        );
    }

    /// A script or a hub that reads `hub next --json` breaks without
    /// a word when a field is renamed or a null goes missing.
    #[test]
    fn format_news_json_matches_example_object() {
        let cases = [
            (
                "report",
                News::Report {
                    name: "docs-fix".to_owned(),
                    mtime_ns: 100,
                    missed: false,
                },
                Some(131_204),
                None,
                r#"{"news":"report","name":"docs-fix","detail":null,"hub_context_tokens":131204,"hub_warning":null}"#,
            ),
            (
                "not-sent",
                News::NotSent {
                    name: "docs-fix".to_owned(),
                    reason: "the session is gone".to_owned(),
                },
                None,
                None,
                r#"{"news":"not_sent","name":"docs-fix","detail":"the session is gone","hub_context_tokens":null,"hub_warning":null}"#,
            ),
            (
                "board-over",
                News::BoardOver(CardBoardCounts {
                    active: 10,
                    in_review: 18,
                    active_limit: 8,
                    in_review_limit: 6,
                }),
                Some(131_204),
                None,
                r#"{"news":"board_over","name":null,"detail":"active 10 of 8, in-review 18 of 6","hub_context_tokens":131204,"hub_warning":null}"#,
            ),
            (
                "unnamed-hub-pane",
                News::Timeout,
                Some(131_204),
                Some("hub pane has no name -> herdr agent rename w1:p3 NAME"),
                r#"{"news":"timeout","name":null,"detail":null,"hub_context_tokens":131204,"hub_warning":"hub pane has no name -> herdr agent rename w1:p3 NAME"}"#,
            ),
        ];

        for (case_name, news, hub_tokens, hub_warning, expected) in cases {
            let printed: Value =
                serde_json::from_str(&format_news_json(&news, hub_tokens, hub_warning)).unwrap();

            let expected: Value = serde_json::from_str(expected).unwrap();
            assert_eq!(printed, expected, "{case_name}");
        }
    }
}
