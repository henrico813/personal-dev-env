//! Works out one session's lifecycle state from its facts. It makes
//! no external calls. Read `decide_lifecycle` first. Its rules apply
//! in order and the first match wins, so a blocked session is
//! `flagged` even when its card's work is over. The later tidy pass
//! closes or parks a session only in the `to-close` or `to-park`
//! state, so each rule that gives one of those decides what the hub
//! may close. A session in the user's desk never gets either state,
//! and neither does one that finished less than `FINISH_WAIT` ago.
//!
//! `describe_why` gives the short reason, such as `1 held`, that
//! `hub status` shows in its WHY column and `hub board` shows beside
//! each session that is not kept.

use jiff::SignedDuration;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use super::context::HANDOFF_TOKENS;
use super::hub_names::is_hub_name;
use crate::external::cards::{CardKey, Stage};
use crate::external::git::Unsaved;
use crate::external::herdr::{Agent, AgentKind, AgentStatus};
use crate::messages::outbox::MessageCounts;
use crate::shared::parked_records::ParkedRecord;

/// How long a finished session keeps its tab, so the user can still
/// read its last message there.
const FINISH_WAIT: SignedDuration = SignedDuration::from_mins(10);

/// One session's place in its life. Each `match` on it must name
/// every state. Code that forgets to handle a new state then fails to
/// build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Lifecycle {
    Working,
    WaitsOnHub,
    WaitsOnUser,
    Kept(KeptReason),
    ToClose,
    ToPark,
    Parked,
}

impl Lifecycle {
    /// Returns the word `run_status` shows, such as `hub` or `to-park`.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Lifecycle::Working => "working",
            Lifecycle::WaitsOnHub => "hub",
            Lifecycle::WaitsOnUser => "flagged",
            Lifecycle::Kept(_) => "kept",
            Lifecycle::ToClose => "to-close",
            Lifecycle::ToPark => "to-park",
            Lifecycle::Parked => "parked",
        }
    }

    /// Returns the state's place in the status table and counts line,
    /// working first and parked last.
    pub(crate) fn rank(self) -> u8 {
        match self {
            Lifecycle::Working => 0,
            Lifecycle::WaitsOnHub => 1,
            Lifecycle::WaitsOnUser => 2,
            Lifecycle::Kept(_) => 3,
            Lifecycle::ToClose => 4,
            Lifecycle::ToPark => 5,
            Lifecycle::Parked => 6,
        }
    }
}

/// Why a finished session stays open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum KeptReason {
    UnsavedFiles,
    Unpushed,
    GitFailed,
    UserInPane,
    ApprovalWaits,
    NewerRequest,
    RecentRequest,
    CannotReopen,
    AnotherHub,
    OtherMachine,
    Yours,
    CardUnknown,
    WaitsOnJob,
    InDesk,
    JustFinished,
}

impl KeptReason {
    /// Returns the short words `run_status` shows, such as
    /// `unsaved files`.
    pub(crate) fn label(self) -> &'static str {
        match self {
            KeptReason::UnsavedFiles => "unsaved files",
            KeptReason::Unpushed => "unpushed",
            KeptReason::GitFailed => "git failed",
            KeptReason::UserInPane => "user in pane",
            KeptReason::ApprovalWaits => "approval waits",
            KeptReason::NewerRequest => "request needs a newer hub",
            KeptReason::RecentRequest => "request in the last hour",
            KeptReason::CannotReopen => "cannot reopen",
            KeptReason::AnotherHub => "another hub",
            KeptReason::OtherMachine => "other machine",
            KeptReason::Yours => "yours",
            KeptReason::CardUnknown => "card unknown",
            KeptReason::WaitsOnJob => "waits on a job",
            KeptReason::InDesk => "in your desk",
            KeptReason::JustFinished => "finished under 10 min ago",
        }
    }
}

/// A session's state, and the short reason a person reads beside it,
/// such as `blocked` or the worktree that holds unsaved files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Verdict {
    pub state: Lifecycle,
    pub why: String,
}

impl Verdict {
    /// Returns the why, or the state's word when the why is empty, such
    /// as `working`.
    pub(crate) fn pick_why_or_state(&self) -> &str {
        if self.why.is_empty() {
            self.state.word()
        } else {
            &self.why
        }
    }
}

/// Everything `decide_lifecycle` needs about one session.
#[derive(Clone, Debug)]
pub(crate) struct SessionFacts {
    pub name: String,
    /// `None` when the session is parked and has no tab.
    pub agent: Option<Agent>,
    pub parked: Option<ParkedRecord>,
    pub card: Option<CardFacts>,
    /// The card cannot be read, because a `Cards` call failed.
    pub card_unknown: bool,
    pub reports: ReportFacts,
    pub messages: MessageCounts,
    pub unsaved: Unsaved,
    /// True when a pending, approved or running approval request
    /// came from this session's pane or session ID. Such a request
    /// asks the user to approve a change to a tool, most often a pull
    /// request. A request file
    /// that does not parse sets it for every running session.
    pub approval_pending: bool,
    /// True when this session's pane or session ID filed a request
    /// file of a version newer than this hub reads, changed in the
    /// last four hours. A newer pdev may still answer or run it.
    pub request_needs_newer_hub: bool,
    /// True when this session's pane or session ID filed an
    /// approval request that is not open and changed in the
    /// last hour. A worker that just merged one pull request may still
    /// have more to do.
    pub filed_request_recently: bool,
    /// The run folder holds a wait record of this session that the watch
    /// has not ended, as while the worker waits on CI before a merge.
    pub wait_open: bool,
    /// A `handoff` event of this run named this session's OpenCode
    /// session ID as the old hub.
    pub handed_off: bool,
    /// The session's tab is in the desk, the workspace `hub desk` makes
    /// for the user's own sessions.
    pub in_desk: bool,
    /// How long ago the session finished. That is when the hub read
    /// its last report or, for an old hub, when a `handoff` event named
    /// it, whichever is later. `None` when neither happened.
    pub finished_ago: Option<SignedDuration>,
    pub context_tokens: Option<u64>,
}

/// What the lifecycle needs from the session's card.
#[derive(Clone, Debug)]
pub(crate) struct CardFacts {
    pub key: CardKey,
    pub stage: Stage,
    /// The card holds an Open Questions item that `hub waiting` lists.
    pub has_open_question: bool,
    /// A later session on the same card runs, as after a handoff.
    pub newer_session_live: bool,
    /// The card comes from the session's newest report, not its name
    /// or session ID.
    pub from_report: bool,
}

/// What the run folder says about the session's reports.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ReportFacts {
    pub unread: bool,
    pub ever_reported: bool,
    /// The hub delivered a message after its last read report.
    pub replied_since_report: bool,
    /// The newest report holds a review block.
    pub newest_has_review: bool,
}

/// Applies the lifecycle rules in order and returns the first that
/// matches. A desk session that the rules would close or park is kept
/// instead, since the user put it there and closes it themselves. So
/// is one that finished less than `FINISH_WAIT` ago, with the minutes
/// left in its why.
pub(crate) fn decide_lifecycle(facts: &SessionFacts) -> Verdict {
    let verdict = apply_lifecycle_rules(facts);
    let wait_left = facts
        .finished_ago
        .map(|ago| FINISH_WAIT - ago)
        .filter(|left| left.is_positive());
    match (verdict.state, wait_left) {
        (Lifecycle::ToClose | Lifecycle::ToPark, _) if facts.in_desk => {
            make_kept(KeptReason::InDesk)
        }
        (Lifecycle::ToClose | Lifecycle::ToPark, Some(left)) => {
            let why = format!("finished, {} min left", count_minutes_up(left));
            make_kept_why(KeptReason::JustFinished, why)
        }
        _ => verdict,
    }
}

/// Counts whole minutes, rounding up, so 30 seconds left shows as 1.
fn count_minutes_up(duration: SignedDuration) -> i64 {
    (duration.as_secs() + 59) / 60
}

/// Returns the verdict of the first lifecycle rule that matches.
fn apply_lifecycle_rules(facts: &SessionFacts) -> Verdict {
    let stage = facts.card.as_ref().map(|card| card.stage);
    // Rule 1. Facts give a session with no running agent only for a
    // parked record. Its record goes once its card's work is over.
    let Some(agent) = &facts.agent else {
        return match stage {
            Some(Stage::Done | Stage::Dropped) => make_verdict(Lifecycle::ToClose, "card done"),
            _ => make_verdict(Lifecycle::Parked, ""),
        };
    };
    // Rule 2. git runs only on this machine, so the hub never closes a
    // session on another one.
    if agent.machine.is_some() {
        return match (find_tab_wait(agent), agent.status) {
            (Some(why), _) => make_verdict(Lifecycle::WaitsOnUser, why),
            (None, AgentStatus::Working) => make_verdict(Lifecycle::Working, ""),
            (None, _) => make_kept(KeptReason::OtherMachine),
        };
    }
    // Rule 3. Only the user can move these on.
    if let Some(why) = find_tab_wait(agent) {
        return make_verdict(Lifecycle::WaitsOnUser, why);
    }
    if facts
        .card
        .as_ref()
        .is_some_and(|card| card.has_open_question)
    {
        return make_verdict(Lifecycle::WaitsOnUser, "open question");
    }
    // Rule 4. A session in an unknown state is never closed.
    match agent.status {
        AgentStatus::Working => return make_verdict(Lifecycle::Working, ""),
        AgentStatus::Unknown => return make_verdict(Lifecycle::Working, "state unknown"),
        AgentStatus::Idle | AgentStatus::Done | AgentStatus::Blocked => {}
    }
    // Rule 5. The hub owes it a read, or a message still waits.
    if facts.reports.unread {
        return make_verdict(Lifecycle::WaitsOnHub, "unread report");
    }
    if facts.messages.has_any() {
        return make_verdict(Lifecycle::WaitsOnHub, "");
    }
    // Rule 6. An old hub closes only once `run_handoff` or `run_adopt`
    // named it, and not while the user types in it or its approval
    // waits.
    if is_hub_name(&facts.name) {
        return if facts.handed_off {
            make_close_unless_user_waits(facts, agent, "handed off")
        } else {
            make_kept(KeptReason::AnotherHub)
        };
    }
    // Rules 7 to 10 close or park by the card's stage, so a card that
    // cannot be read keeps the session.
    if facts.card_unknown {
        return make_kept(KeptReason::CardUnknown);
    }
    match (&facts.card, stage) {
        // Rule 7. The card's work goes on. A newer session owns the
        // worktree, so closing this tab changes no file. A card needing
        // the user's review that the newest report names counts too,
        // since its worker may still have merges to run. A card review
        // ends with the report that holds its review, and its worker
        // keeps the worktree too.
        (Some(card), Some(Stage::Draft | Stage::Todo | Stage::Active | Stage::InReview))
            if is_card_work_going_on(card) =>
        {
            let is_review = is_card_review_session(&facts.name);
            if is_review && facts.reports.newest_has_review {
                make_close_unless_user_waits(facts, agent, "review read")
            } else if card.newer_session_live {
                make_close_unless_user_waits(facts, agent, "newer session")
            } else if !facts.reports.ever_reported {
                // The hub adopts such a session, so it waits on the hub
                // and not on the user.
                make_verdict(Lifecycle::WaitsOnHub, "never reported")
            } else if facts.reports.replied_since_report {
                make_verdict(Lifecycle::WaitsOnHub, "idle after reply")
            } else {
                make_verdict(Lifecycle::WaitsOnHub, "no reply yet")
            }
        }
        // Rule 8. A finished worker waits for the user's review or for
        // people outside the team, and parking keeps a way back to it.
        (Some(_), Some(Stage::InReview | Stage::Blocked)) => find_kept_reason(facts, agent, true)
            .unwrap_or_else(|| make_verdict(Lifecycle::ToPark, "")),
        // Rule 9. Nothing waits on the session of a card whose work
        // is over.
        (Some(_), _) => find_kept_reason(facts, agent, false)
            .unwrap_or_else(|| make_verdict(Lifecycle::ToClose, "card done")),
        // Rule 10. A session with no card that never reported is the
        // user's own.
        (None, _) if !facts.reports.ever_reported => make_kept(KeptReason::Yours),
        (None, _) => find_kept_reason(facts, agent, false)
            .unwrap_or_else(|| make_verdict(Lifecycle::ToClose, "report read")),
    }
}

/// Tells whether rule 7 covers the card. An in-review card counts only
/// when the newest report names it.
fn is_card_work_going_on(card: &CardFacts) -> bool {
    let is_in_review = card.stage == Stage::InReview;
    !is_in_review || card.from_report
}

/// Tells whether a session reviews its card's code, as
/// `demo-12-review-1` does. Its role, the part of its name after the
/// card key, is `review-` and a number, so a role such as `reviewfix`
/// is a worker's.
pub(crate) fn is_card_review_session(name: &str) -> bool {
    let Some(key) = CardKey::find_in_name(name) else {
        return false;
    };
    let role = name.get(key.as_str().len()..).unwrap_or_default();
    let number = role.strip_prefix("-review-").unwrap_or_default();
    let has_number = !number.is_empty();
    let is_all_digits = number.bytes().all(|byte| byte.is_ascii_digit());
    has_number && is_all_digits
}

/// Returns why a live session waits in its tab for the user, `blocked`
/// or `needs you`, or `None` when it does not. Rules 2 and 3 flag a
/// session by it, and the board and `run_waiting` list sessions by it,
/// so they name the same sessions while a hub runs. With no hub running
/// the board lists none, and `run_waiting` still lists them. A session
/// at work on another machine never waits, even when marked.
pub(crate) fn find_tab_wait(agent: &Agent) -> Option<&'static str> {
    let on_other_machine = agent.machine.is_some();
    let is_working = agent.status == AgentStatus::Working;
    if on_other_machine && is_working {
        return None;
    }
    if agent.status == AgentStatus::Blocked {
        return Some("blocked");
    }
    agent.marked.then_some("needs you")
}

/// Returns the first check that keeps a finished session open. The
/// checks look for unsaved work, then the user in its pane, then a
/// waiting or recent approval request, then an open wait record. A
/// session that would be parked also needs a way to reopen it.
fn find_kept_reason(facts: &SessionFacts, agent: &Agent, needs_reopen: bool) -> Option<Verdict> {
    match &facts.unsaved {
        Unsaved::Clean => {}
        Unsaved::Files(worktree) => {
            let why = format!("unsaved files in {}", worktree.display());
            return Some(make_kept_why(KeptReason::UnsavedFiles, why));
        }
        Unsaved::Commits(worktree) => {
            let why = format!("unpushed in {}", worktree.display());
            return Some(make_kept_why(KeptReason::Unpushed, why));
        }
        Unsaved::GitFailed(message) => {
            let why = format!("git failed, {message}");
            return Some(make_kept_why(KeptReason::GitFailed, why));
        }
        // Facts look with git before any session reaches these rules,
        // so this means git never ran, and nothing is known to be safe.
        Unsaved::NotChecked => {
            let why = "git failed, it did not run".to_owned();
            return Some(make_kept_why(KeptReason::GitFailed, why));
        }
    }
    if let Some(verdict) = find_focus_or_approval(facts, agent) {
        return Some(verdict);
    }
    if facts.wait_open {
        return Some(make_kept(KeptReason::WaitsOnJob));
    }
    let can_reopen = agent.kind == AgentKind::OpenCode && agent.session_id.is_some();
    if needs_reopen && !can_reopen {
        return Some(make_kept(KeptReason::CannotReopen));
    }
    None
}

/// Returns `to-close` with WHY, unless the user is in the pane or a
/// approval request waits or changed lately. git does not look,
/// since a newer hub or session owns the worktree.
fn make_close_unless_user_waits(facts: &SessionFacts, agent: &Agent, why: &str) -> Verdict {
    find_focus_or_approval(facts, agent).unwrap_or_else(|| make_verdict(Lifecycle::ToClose, why))
}

/// Returns a kept verdict when the user is in the pane, or an
/// approval request from it waits, may wait or changed in the last
/// hour.
fn find_focus_or_approval(facts: &SessionFacts, agent: &Agent) -> Option<Verdict> {
    if agent.focused {
        return Some(make_kept(KeptReason::UserInPane));
    }
    if facts.approval_pending {
        return Some(make_kept(KeptReason::ApprovalWaits));
    }
    if facts.request_needs_newer_hub {
        return Some(make_kept(KeptReason::NewerRequest));
    }
    if facts.filed_request_recently {
        return Some(make_kept(KeptReason::RecentRequest));
    }
    None
}

/// Returns a verdict whose why is plain text.
fn make_verdict(state: Lifecycle, why: &str) -> Verdict {
    Verdict {
        state,
        why: why.to_owned(),
    }
}

/// Returns a kept verdict whose why is the reason's label.
fn make_kept(reason: KeptReason) -> Verdict {
    make_kept_why(reason, reason.label().to_owned())
}

/// Returns a kept verdict with a longer why, such as the worktree.
fn make_kept_why(reason: KeptReason, why: String) -> Verdict {
    Verdict {
        state: Lifecycle::Kept(reason),
        why,
    }
}

/// Returns the short WHY cell, such as `unread report` or `1 held`,
/// with `hand off` added at `HANDOFF_TOKENS` or more, or `-` when
/// nothing needs saying.
pub(crate) fn describe_why(
    facts: &SessionFacts,
    verdict: &Verdict,
    time_zone: &TimeZone,
) -> String {
    let mut parts = Vec::new();
    if !verdict.why.is_empty() {
        parts.push(verdict.why.clone());
    }
    if let (Lifecycle::Parked, Some(record)) = (verdict.state, &facts.parked) {
        let parked_at = record.parked_at.to_zoned(time_zone.clone());
        parts.push(format!("since {}", parked_at.strftime("%m-%d %H:%M")));
    }
    if facts.messages.held > 0 {
        parts.push(format!("{} held", facts.messages.held));
    }
    if facts.messages.unsure > 0 {
        parts.push("unsure".to_owned());
    }
    if facts.messages.not_sent > 0 {
        parts.push("not sent".to_owned());
    }
    if facts.context_tokens >= Some(HANDOFF_TOKENS) {
        parts.push("hand off".to_owned());
    }
    if parts.is_empty() {
        "-".to_owned()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::sessions::test_values::{make_agent, make_facts, make_parked_record};

    /// One row of the state table.
    struct Row {
        id: &'static str,
        facts: SessionFacts,
        expected: Lifecycle,
    }

    /// The state table. Each row changes the base worker from
    /// `make_facts`, which gives `to-park`, in one way.
    fn make_lifecycle_rows() -> Vec<Row> {
        let worker = "demo-kb-007-impl";
        let base = make_facts(worker);
        let make_facts_with_status = |status| SessionFacts {
            agent: Some(Agent {
                session_id: Some("ses_worker".to_owned()),
                ..make_agent(worker, status)
            }),
            ..make_facts(worker)
        };
        let make_facts_with_stage = |stage| {
            let mut facts = make_facts(worker);
            facts.card.as_mut().unwrap().stage = stage;
            facts
        };
        let make_facts_with_agent = |change: fn(&mut Agent)| {
            let mut facts = make_facts(worker);
            change(facts.agent.as_mut().unwrap());
            facts
        };
        let make_active_facts_with_reports = |reports| SessionFacts {
            reports,
            ..make_facts_with_stage(Stage::Active)
        };
        let make_hub_facts = |handed_off| SessionFacts {
            name: "kanban-hub-16".to_owned(),
            agent: Some(make_agent("kanban-hub-16", AgentStatus::Idle)),
            card: None,
            handed_off,
            ..make_facts(worker)
        };
        let make_no_card_facts = |name: &str, ever_reported| SessionFacts {
            name: name.to_owned(),
            agent: Some(make_agent(name, AgentStatus::Idle)),
            card: None,
            reports: ReportFacts {
                ever_reported,
                ..ReportFacts::default()
            },
            ..make_facts(worker)
        };
        let make_card_review_facts = |ever_reported, newest_has_review| SessionFacts {
            name: "demo-kb-007-review-1".to_owned(),
            agent: Some(make_agent("demo-kb-007-review-1", AgentStatus::Idle)),
            reports: ReportFacts {
                ever_reported,
                newest_has_review,
                ..ReportFacts::default()
            },
            ..make_facts_with_stage(Stage::Active)
        };
        let make_parked_facts = |stage| SessionFacts {
            agent: None,
            parked: Some(make_parked_record(worker)),
            ..make_facts_with_stage(stage)
        };
        let worktree = PathBuf::from("/home/u/wt/demo-kb-007");
        vec![
            Row {
                id: "parked",
                facts: make_parked_facts(Stage::InReview),
                expected: Lifecycle::Parked,
            },
            Row {
                id: "parked-card-done",
                facts: make_parked_facts(Stage::Done),
                expected: Lifecycle::ToClose,
            },
            Row {
                id: "other-machine-idle",
                facts: make_facts_with_agent(|agent| agent.machine = Some("laptop".to_owned())),
                expected: Lifecycle::Kept(KeptReason::OtherMachine),
            },
            Row {
                id: "other-machine-working-marked",
                facts: make_facts_with_agent(|agent| {
                    agent.machine = Some("laptop".to_owned());
                    agent.status = AgentStatus::Working;
                    agent.marked = true;
                }),
                expected: Lifecycle::Working,
            },
            Row {
                id: "blocked-card-done",
                facts: SessionFacts {
                    agent: Some(make_agent(worker, AgentStatus::Blocked)),
                    ..make_facts_with_stage(Stage::Done)
                },
                expected: Lifecycle::WaitsOnUser,
            },
            Row {
                id: "marked",
                facts: make_facts_with_agent(|agent| agent.marked = true),
                expected: Lifecycle::WaitsOnUser,
            },
            Row {
                id: "open-question",
                facts: {
                    let mut facts = make_facts(worker);
                    facts.card.as_mut().unwrap().has_open_question = true;
                    facts
                },
                expected: Lifecycle::WaitsOnUser,
            },
            Row {
                id: "working",
                facts: make_facts_with_status(AgentStatus::Working),
                expected: Lifecycle::Working,
            },
            Row {
                id: "unknown",
                facts: make_facts_with_status(AgentStatus::Unknown),
                expected: Lifecycle::Working,
            },
            Row {
                id: "unread-report",
                facts: SessionFacts {
                    reports: ReportFacts {
                        unread: true,
                        ever_reported: true,
                        replied_since_report: false,
                        newest_has_review: false,
                    },
                    ..make_facts(worker)
                },
                expected: Lifecycle::WaitsOnHub,
            },
            Row {
                id: "not-sent",
                facts: SessionFacts {
                    messages: MessageCounts {
                        not_sent: 1,
                        ..MessageCounts::default()
                    },
                    ..make_facts(worker)
                },
                expected: Lifecycle::WaitsOnHub,
            },
            Row {
                id: "handed-off-hub",
                facts: make_hub_facts(true),
                expected: Lifecycle::ToClose,
            },
            Row {
                id: "handed-off-focused",
                facts: {
                    let mut facts = make_hub_facts(true);
                    facts.agent.as_mut().unwrap().focused = true;
                    facts
                },
                expected: Lifecycle::Kept(KeptReason::UserInPane),
            },
            Row {
                id: "other-hub",
                facts: make_hub_facts(false),
                expected: Lifecycle::Kept(KeptReason::AnotherHub),
            },
            Row {
                id: "handed-off",
                facts: {
                    let mut facts = make_facts_with_stage(Stage::Active);
                    facts.card.as_mut().unwrap().newer_session_live = true;
                    facts
                },
                expected: Lifecycle::ToClose,
            },
            Row {
                id: "handed-off-approval",
                facts: {
                    let mut facts = make_facts_with_stage(Stage::Active);
                    facts.card.as_mut().unwrap().newer_session_live = true;
                    facts.approval_pending = true;
                    facts
                },
                expected: Lifecycle::Kept(KeptReason::ApprovalWaits),
            },
            Row {
                id: "card-unknown",
                facts: SessionFacts {
                    card: None,
                    card_unknown: true,
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::CardUnknown),
            },
            Row {
                id: "never-reported",
                facts: make_active_facts_with_reports(ReportFacts::default()),
                expected: Lifecycle::WaitsOnHub,
            },
            Row {
                id: "read-no-reply",
                facts: make_active_facts_with_reports(ReportFacts {
                    ever_reported: true,
                    ..ReportFacts::default()
                }),
                expected: Lifecycle::WaitsOnHub,
            },
            Row {
                id: "card-review-read",
                facts: make_card_review_facts(true, true),
                expected: Lifecycle::ToClose,
            },
            Row {
                id: "card-review-asked-question",
                facts: make_card_review_facts(true, false),
                expected: Lifecycle::WaitsOnHub,
            },
            Row {
                id: "card-review-never-reported",
                facts: make_card_review_facts(false, false),
                expected: Lifecycle::WaitsOnHub,
            },
            Row {
                id: "review-clean",
                facts: base,
                expected: Lifecycle::ToPark,
            },
            Row {
                id: "blocked-clean",
                facts: make_facts_with_stage(Stage::Blocked),
                expected: Lifecycle::ToPark,
            },
            Row {
                id: "review-files",
                facts: SessionFacts {
                    unsaved: Unsaved::Files(worktree.clone()),
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::UnsavedFiles),
            },
            Row {
                id: "review-unpushed",
                facts: SessionFacts {
                    unsaved: Unsaved::Commits(worktree),
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::Unpushed),
            },
            Row {
                id: "review-git-failed",
                facts: SessionFacts {
                    unsaved: Unsaved::GitFailed("not a git repository".to_owned()),
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::GitFailed),
            },
            Row {
                id: "review-focused",
                facts: make_facts_with_agent(|agent| agent.focused = true),
                expected: Lifecycle::Kept(KeptReason::UserInPane),
            },
            Row {
                id: "review-approval",
                facts: SessionFacts {
                    approval_pending: true,
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::ApprovalWaits),
            },
            Row {
                id: "review-open-wait",
                facts: SessionFacts {
                    wait_open: true,
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::WaitsOnJob),
            },
            Row {
                id: "review-approval-and-newer-request",
                facts: SessionFacts {
                    approval_pending: true,
                    request_needs_newer_hub: true,
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::ApprovalWaits),
            },
            Row {
                id: "done-newer-request",
                facts: SessionFacts {
                    request_needs_newer_hub: true,
                    ..make_facts_with_stage(Stage::Done)
                },
                expected: Lifecycle::Kept(KeptReason::NewerRequest),
            },
            Row {
                id: "done-recent-request",
                facts: SessionFacts {
                    filed_request_recently: true,
                    ..make_facts_with_stage(Stage::Done)
                },
                expected: Lifecycle::Kept(KeptReason::RecentRequest),
            },
            Row {
                id: "review-codex",
                facts: make_facts_with_agent(|agent| {
                    agent.kind = AgentKind::Other("codex".to_owned())
                }),
                expected: Lifecycle::Kept(KeptReason::CannotReopen),
            },
            Row {
                id: "review-no-session-id",
                facts: make_facts_with_agent(|agent| agent.session_id = None),
                expected: Lifecycle::Kept(KeptReason::CannotReopen),
            },
            Row {
                id: "done-clean",
                facts: make_facts_with_stage(Stage::Done),
                expected: Lifecycle::ToClose,
            },
            Row {
                id: "done-files",
                facts: SessionFacts {
                    unsaved: Unsaved::Files(PathBuf::from("/home/u/wt/demo-kb-007")),
                    ..make_facts_with_stage(Stage::Done)
                },
                expected: Lifecycle::Kept(KeptReason::UnsavedFiles),
            },
            Row {
                id: "done-focused",
                facts: {
                    let mut facts = make_facts_with_stage(Stage::Done);
                    facts.agent.as_mut().unwrap().focused = true;
                    facts
                },
                expected: Lifecycle::Kept(KeptReason::UserInPane),
            },
            Row {
                id: "done-not-checked",
                facts: SessionFacts {
                    unsaved: Unsaved::NotChecked,
                    ..make_facts_with_stage(Stage::Done)
                },
                expected: Lifecycle::Kept(KeptReason::GitFailed),
            },
            Row {
                id: "desk-review-clean",
                facts: SessionFacts {
                    in_desk: true,
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::InDesk),
            },
            Row {
                id: "desk-done-clean",
                facts: SessionFacts {
                    in_desk: true,
                    ..make_facts_with_stage(Stage::Done)
                },
                expected: Lifecycle::Kept(KeptReason::InDesk),
            },
            Row {
                id: "review-just-finished",
                facts: SessionFacts {
                    finished_ago: Some(SignedDuration::from_mins(9)),
                    ..make_facts(worker)
                },
                expected: Lifecycle::Kept(KeptReason::JustFinished),
            },
            Row {
                id: "no-card-never-reported",
                facts: make_no_card_facts("notes", false),
                expected: Lifecycle::Kept(KeptReason::Yours),
            },
            Row {
                id: "no-card-report-read",
                facts: make_no_card_facts("notes", true),
                expected: Lifecycle::ToClose,
            },
            Row {
                id: "session-review",
                facts: make_no_card_facts("review-kanban-hub-16", true),
                expected: Lifecycle::ToClose,
            },
        ]
    }

    /// The tidy pass will close every `to-close` session and park
    /// every `to-park` one. A rule out of order, or a check left out,
    /// can close a tab that holds unsaved work, a pending approval, or
    /// the user's own typing. A blocked session whose card's work is
    /// over must still reach the user.
    #[test]
    fn decide_lifecycle_matches_state_table() {
        for row in make_lifecycle_rows() {
            let verdict = decide_lifecycle(&row.facts);

            assert_eq!(verdict.state, row.expected, "{}", row.id);
        }
    }

    /// A new state or kept reason can change what the tidy pass
    /// closes. Without a row in the state table, no test catches that
    /// change. The match below has no catch-all arm, so a new variant
    /// fails to build here until someone lists it and gives it a row.
    #[test]
    fn lifecycle_table_has_row_for_every_state() {
        let rows = make_lifecycle_rows();
        let reasons = [
            KeptReason::UnsavedFiles,
            KeptReason::Unpushed,
            KeptReason::GitFailed,
            KeptReason::UserInPane,
            KeptReason::ApprovalWaits,
            KeptReason::NewerRequest,
            KeptReason::RecentRequest,
            KeptReason::CannotReopen,
            KeptReason::AnotherHub,
            KeptReason::OtherMachine,
            KeptReason::Yours,
            KeptReason::CardUnknown,
            KeptReason::WaitsOnJob,
            KeptReason::InDesk,
            KeptReason::JustFinished,
        ];
        let mut states = vec![
            Lifecycle::Working,
            Lifecycle::WaitsOnHub,
            Lifecycle::WaitsOnUser,
            Lifecycle::ToClose,
            Lifecycle::ToPark,
            Lifecycle::Parked,
        ];
        states.extend(reasons.map(Lifecycle::Kept));

        for state in states {
            match state {
                Lifecycle::Working
                | Lifecycle::WaitsOnHub
                | Lifecycle::WaitsOnUser
                | Lifecycle::Kept(
                    KeptReason::UnsavedFiles
                    | KeptReason::Unpushed
                    | KeptReason::GitFailed
                    | KeptReason::UserInPane
                    | KeptReason::ApprovalWaits
                    | KeptReason::NewerRequest
                    | KeptReason::RecentRequest
                    | KeptReason::CannotReopen
                    | KeptReason::AnotherHub
                    | KeptReason::OtherMachine
                    | KeptReason::Yours
                    | KeptReason::CardUnknown
                    | KeptReason::WaitsOnJob
                    | KeptReason::InDesk
                    | KeptReason::JustFinished,
                )
                | Lifecycle::ToClose
                | Lifecycle::ToPark
                | Lifecycle::Parked => {}
            }
            assert!(
                rows.iter().any(|row| row.expected == state),
                "{state:?} has no row"
            );
        }
    }

    /// The user reads a finished session's last message in its tab, so
    /// the tidy pass must not close or park it for 10 minutes. The
    /// status table and `hub clean --dry-run` show the minutes left,
    /// rounded up, so the last minute never reads as 0.
    #[test]
    fn decide_lifecycle_waits_ten_minutes_after_finish() {
        let finished_at = |seconds, stage| {
            let mut facts = make_facts("demo-kb-007-impl");
            facts.card.as_mut().unwrap().stage = stage;
            facts.finished_ago = Some(SignedDuration::from_secs(seconds));
            facts
        };
        let cases = [
            (
                "park-9-min-30-s",
                finished_at(9 * 60 + 30, Stage::InReview),
                Lifecycle::Kept(KeptReason::JustFinished),
                "finished, 1 min left",
            ),
            (
                "close-just-now",
                finished_at(0, Stage::Done),
                Lifecycle::Kept(KeptReason::JustFinished),
                "finished, 10 min left",
            ),
            (
                "close-10-min",
                finished_at(10 * 60, Stage::Done),
                Lifecycle::ToClose,
                "card done",
            ),
        ];

        for (case_name, facts, state, why) in cases {
            let verdict = decide_lifecycle(&facts);

            assert_eq!(
                (verdict.state, verdict.why.as_str()),
                (state, why),
                "{case_name}"
            );
        }
    }
}
