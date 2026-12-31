//! Derives one card's state from the board read's facts. The board
//! read already holds every fact it uses. Read `derive_card_state`
//! first. It reads no file and no clock.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::pull_request_list::CheckResult;
use crate::decisions::questions::{LISTED_STAGES, read_item_state};
use crate::external::cards::{CardKey, CardNote, ListedCard, Stage};
use crate::external::git::MergeTreeState;
use crate::external::requests::SavedRequest;

/// Whether a card can start, or where its work stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Readiness {
    /// A todo card with criteria and no unfinished card in `depends_on`.
    Ready,
    /// A todo card that `depends_on` holds back, with the key or text
    /// of the entry that does, such as `DEMO-10`.
    WaitingOn(String),
    /// A draft card, or a todo card with no criteria.
    NeedsCriteria,
    InProgress,
    InReview,
    /// A blocked card. A done or dropped card reads the same but never
    /// reaches the board.
    BlockedExternal,
}

impl Readiness {
    /// Returns the lowercase word `hub board --json` prints, such as
    /// `waiting_on`.
    pub(crate) fn as_word(&self) -> &'static str {
        match self {
            Readiness::Ready => "ready",
            Readiness::WaitingOn(_) => "waiting_on",
            Readiness::NeedsCriteria => "needs_criteria",
            Readiness::InProgress => "in_progress",
            Readiness::InReview => "in_review",
            Readiness::BlockedExternal => "blocked_external",
        }
    }
}

/// The one fixed word for what happens next on a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum NextStep {
    // The user's steps, for which `needs_owner` is true.
    ApproveRequest,
    AnswerQuestion,
    CheckStalled,
    /// A conflict no rebase can settle, such as a deleted or binary file.
    ResolveConflict,
    /// A queued card whose criteria changed after the user queued it.
    ReapproveCard,
    /// A draft card with a proposal that waits for the user.
    ReviewRefinement,
    ReviewPr,
    // An agent's steps and the queue, for which it is false.
    FixCi,
    RebasePr,
    WaitWorker,
    StartWorker,
    PickUp,
    /// A todo card with an unfinished card in `depends_on`.
    WaitCard,
    AddCriteria,
    WaitExternal,
}

impl NextStep {
    /// Returns the lowercase word `hub board --json` prints, such as
    /// `fix_ci`.
    pub(crate) fn as_word(self) -> &'static str {
        match self {
            NextStep::ApproveRequest => "approve_request",
            NextStep::AnswerQuestion => "answer_question",
            NextStep::CheckStalled => "check_stalled",
            NextStep::ResolveConflict => "resolve_conflict",
            NextStep::ReapproveCard => "reapprove_card",
            NextStep::ReviewRefinement => "review_refinement",
            NextStep::ReviewPr => "review_pr",
            NextStep::FixCi => "fix_ci",
            NextStep::RebasePr => "rebase_pr",
            NextStep::WaitWorker => "wait_worker",
            NextStep::StartWorker => "start_worker",
            NextStep::PickUp => "pick_up",
            NextStep::WaitCard => "wait_card",
            NextStep::AddCriteria => "add_criteria",
            NextStep::WaitExternal => "wait_external",
        }
    }

    /// Returns whether the step is the user's.
    pub(crate) fn needs_owner(self) -> bool {
        match self {
            NextStep::ApproveRequest
            | NextStep::AnswerQuestion
            | NextStep::CheckStalled
            | NextStep::ResolveConflict
            | NextStep::ReapproveCard
            | NextStep::ReviewRefinement
            | NextStep::ReviewPr => true,
            NextStep::FixCi
            | NextStep::RebasePr
            | NextStep::WaitWorker
            | NextStep::StartWorker
            | NextStep::PickUp
            | NextStep::WaitCard
            | NextStep::AddCriteria
            | NextStep::WaitExternal => false,
        }
    }
}

/// One card's state, as the board and `hub board --json` show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CardState {
    pub readiness: Readiness,
    pub next: NextStep,
    /// A few words on the step, such as `PR #498 fails`, `Q2` or
    /// `waits on DEMO-10`. For `ReviewPr` with no open pull request it
    /// is the hub's hand-written `next:` line, which is free text.
    pub next_detail: Option<String>,
    /// Always equals `next.needs_owner()`.
    pub needs_owner: bool,
    /// A worker's status line, else a todo card's first criterion.
    pub work_summary: Option<String>,
}

/// One live session that works on the card. `working` is true when
/// Herdr says so, and also while the session's status file is fresh.
pub(crate) struct WorkerFact {
    pub name: String,
    pub working: bool,
    pub status_line: Option<String>,
    /// Why the session waits on the user in its tab, `blocked` or
    /// `needs you`, as `lifecycle::find_tab_wait` gives it.
    pub tab_wait: Option<&'static str>,
}

/// The card's pull request as the `prs` cache gives it.
pub(crate) struct PullRequestFact {
    pub number: u64,
    pub checks: CheckResult,
}

/// Everything `derive_card_state` reads about one card.
pub(crate) struct CardFacts<'a> {
    pub listed: &'a ListedCard,
    /// `None` when the board read holds no note for the card, as for a
    /// todo card no session names.
    pub note: Option<&'a CardNote>,
    /// True when the board read asked for the note and `card` failed.
    pub note_read_failed: bool,
    pub workers: &'a [WorkerFact],
    /// The pending requests that the card's sessions filed.
    pub requests: &'a [SavedRequest],
    pub pull_request: Option<&'a PullRequestFact>,
    /// How the card's branch stands against its base. `None` when the
    /// board read ran no check, as for a card with no local worker.
    pub merge_tree: Option<&'a MergeTreeState>,
    /// Why the card waits in a stalled auto run, such as `not started`.
    pub run_stall: Option<&'a str>,
    /// True when a proposal for the card waits for the user.
    pub has_proposal: bool,
    /// Every card key that exists, to tell an unknown `depends_on`
    /// entry from an open one.
    pub all_keys: &'a BTreeSet<CardKey>,
    pub done_keys: &'a BTreeSet<CardKey>,
    pub dropped_keys: &'a BTreeSet<CardKey>,
}

/// Returns the card's state from the first rule that matches. A
/// request, a question and a stall come before the card's stage, so a
/// card in review with a failing check gives `FixCi`, and
/// `ApproveRequest` once its worker files a request.
pub(crate) fn derive_card_state(facts: &CardFacts<'_>) -> CardState {
    let dependency = find_blocking_dependency(facts);
    let readiness = decide_readiness(facts.listed, &dependency);
    let (next, next_detail) = find_step_before_stage(facts)
        .unwrap_or_else(|| decide_stage_step(facts, &readiness, &dependency));
    CardState {
        readiness,
        next,
        next_detail,
        needs_owner: next.needs_owner(),
        work_summary: find_work_summary(facts),
    }
}

/// The first `depends_on` entry that keeps a todo card from starting.
enum Dependency {
    Clear,
    /// A card that is not done yet.
    Open(CardKey),
    /// A dropped card, which never gets done.
    Dropped(CardKey),
    /// Text that names no card, such as a key typed wrong.
    Unknown(String),
}

/// Returns the first entry of the card's `depends_on` that names no
/// card, a dropped card or an unfinished one.
fn find_blocking_dependency(facts: &CardFacts<'_>) -> Dependency {
    for text in &facts.listed.depends_on {
        let key = text.parse::<CardKey>().ok();
        match key.filter(|key| facts.all_keys.contains(key)) {
            None => return Dependency::Unknown(text.clone()),
            Some(key) if facts.dropped_keys.contains(&key) => return Dependency::Dropped(key),
            Some(key) if !facts.done_keys.contains(&key) => return Dependency::Open(key),
            Some(_) => {}
        }
    }
    Dependency::Clear
}

/// Returns the readiness the card's stage gives. A todo card's also
/// turns on its criteria and `dependency`.
fn decide_readiness(listed: &ListedCard, dependency: &Dependency) -> Readiness {
    match (listed.stage, dependency) {
        (Stage::Todo, Dependency::Open(key) | Dependency::Dropped(key)) => {
            Readiness::WaitingOn(key.as_str().to_owned())
        }
        (Stage::Todo, Dependency::Unknown(text)) => Readiness::WaitingOn(text.clone()),
        (Stage::Todo, _) if listed.has_criteria => Readiness::Ready,
        (Stage::Todo | Stage::Draft, _) => Readiness::NeedsCriteria,
        (Stage::Active, _) => Readiness::InProgress,
        (Stage::InReview, _) => Readiness::InReview,
        (Stage::Blocked | Stage::Done | Stage::Dropped, _) => Readiness::BlockedExternal,
    }
}

/// Returns the step of a pending request, a waiting question or a
/// stall, in that order, which all come before the stage's own step.
fn find_step_before_stage(facts: &CardFacts<'_>) -> Option<(NextStep, Option<String>)> {
    if let Some(request) = facts.requests.first() {
        return Some((NextStep::ApproveRequest, Some(request.summary.clone())));
    }
    // A draft card's questions wait until the card is released. A pick
    // is an item whose work went on with one choice, so it does not wait.
    let lists_questions = LISTED_STAGES.contains(&facts.listed.stage);
    let mut questions = facts.listed.open_questions.iter();
    let question = questions.find(|item| read_item_state(&item.lines).waits());
    if let Some(question) = question.filter(|_| lists_questions) {
        let detail = format!("Q{}", question.number);
        return Some((NextStep::AnswerQuestion, Some(detail)));
    }
    let stall = if facts.note_read_failed {
        Some("card unreadable".to_owned())
    } else if let Some((name, why)) = find_waiting_worker(facts.workers) {
        Some(format!("{name} {why}"))
    } else {
        facts
            .run_stall
            .map(|reason| format!("auto run stalled, {reason}"))
    };
    stall.map(|detail| (NextStep::CheckStalled, Some(detail)))
}

/// Returns the first worker that waits on the user in its tab, as its
/// name and why, such as `docs-fix` and `blocked`.
fn find_waiting_worker(workers: &[WorkerFact]) -> Option<(&str, &'static str)> {
    workers
        .iter()
        .find_map(|worker| Some((worker.name.as_str(), worker.tab_wait?)))
}

/// Returns the step the card's stage gives when
/// `find_step_before_stage` finds none.
fn decide_stage_step(
    facts: &CardFacts<'_>,
    readiness: &Readiness,
    dependency: &Dependency,
) -> (NextStep, Option<String>) {
    let has_worker_at_work = facts.workers.iter().any(|worker| worker.working);
    let is_worked_on = matches!(facts.listed.stage, Stage::Active | Stage::InReview);
    let merge_words = facts.merge_tree.and_then(MergeTreeState::format_words);
    let structural_reason = match facts.merge_tree {
        Some(MergeTreeState::StructuralConflict { reason, .. }) if is_worked_on => Some(reason),
        _ => None,
    };
    // No agent can settle a structural conflict, so the owner's step
    // comes before every step of the stage.
    if let Some(reason) = structural_reason {
        let detail = merge_words.map(|words| format!("{words}, {reason}"));
        return (NextStep::ResolveConflict, detail);
    }
    match facts.listed.stage {
        Stage::InReview => {
            let pull_request = facts.pull_request;
            let number = pull_request.map(|pull_request| pull_request.number);
            let failing = pull_request.filter(|found| found.checks == CheckResult::Fails);
            let has_text_conflict =
                matches!(facts.merge_tree, Some(MergeTreeState::TextConflict { .. }));
            if let Some(PullRequestFact { number, .. }) = failing {
                (NextStep::FixCi, Some(format!("PR #{number} fails")))
            } else if has_text_conflict {
                (NextStep::RebasePr, merge_words)
            } else if has_worker_at_work {
                (NextStep::WaitWorker, None)
            } else {
                // A hand-written line can name a pull request that has
                // merged, so the open one the read found comes first.
                let found = number.map(|number| format!("PR #{number}"));
                let written = facts.note.and_then(|note| note.next_step.clone());
                // Only `behind` is left here. Such a pull request can
                // still be reviewed, so it stays the owner's.
                let detail = match (found.or(written), merge_words) {
                    (Some(detail), Some(words)) => Some(format!("{detail}, {words}")),
                    (detail, words) => detail.or(words),
                };
                (NextStep::ReviewPr, detail)
            }
        }
        Stage::Active if facts.workers.is_empty() => (NextStep::StartWorker, None),
        Stage::Active => (NextStep::WaitWorker, None),
        Stage::Todo => match (dependency, readiness) {
            (Dependency::Unknown(text), _) => (
                NextStep::CheckStalled,
                Some(format!("depends on unknown card {text}")),
            ),
            (Dependency::Dropped(key), _) => (
                NextStep::CheckStalled,
                Some(format!("depends on dropped card {}", key.as_str())),
            ),
            (Dependency::Open(key), _) => (
                NextStep::WaitCard,
                Some(format!("waits on {}", key.as_str())),
            ),
            (Dependency::Clear, Readiness::Ready) => (NextStep::PickUp, None),
            (Dependency::Clear, _) => (NextStep::AddCriteria, None),
        },
        Stage::Draft if facts.has_proposal => {
            (NextStep::ReviewRefinement, Some("review in /qg".to_owned()))
        }
        Stage::Draft => (NextStep::AddCriteria, None),
        Stage::Blocked | Stage::Done | Stage::Dropped => (NextStep::WaitExternal, None),
    }
}

/// Returns the first non-empty status line of a worker, else a todo
/// card's first criterion, else `None`.
fn find_work_summary(facts: &CardFacts<'_>) -> Option<String> {
    let mut status_lines = facts
        .workers
        .iter()
        .filter_map(|worker| worker.status_line.as_ref());
    let status_line = status_lines.find(|line| !line.is_empty());
    let is_todo = facts.listed.stage == Stage::Todo;
    let criterion = Some(&facts.listed.first_criterion).filter(|text| is_todo && !text.is_empty());
    status_line.or(criterion).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::external::cards::OpenItem;
    use crate::external::requests::RequestSource;

    /// One card's facts, owned, so a test changes only what its rule
    /// reads. `DEMO-1` is done, `DEMO-2` is not done and `DEMO-3` is
    /// dropped.
    struct Sample {
        listed: ListedCard,
        note: Option<CardNote>,
        note_read_failed: bool,
        workers: Vec<WorkerFact>,
        requests: Vec<SavedRequest>,
        pull_request: Option<PullRequestFact>,
        merge_tree: Option<MergeTreeState>,
        run_stall: Option<&'static str>,
        has_proposal: bool,
    }

    impl Sample {
        /// A card in `stage` with criteria, no worker and no pull
        /// request.
        fn new(stage: Stage) -> Sample {
            Sample {
                listed: ListedCard {
                    key: "DEMO-9".parse().unwrap(),
                    stage,
                    project: "Demo".to_owned(),
                    title: "Ready card".to_owned(),
                    sessions: Vec::new(),
                    open_questions: Vec::new(),
                    has_criteria: true,
                    first_criterion: "The list shows ready cards".to_owned(),
                    depends_on: Vec::new(),
                    merge_wait: None,
                },
                note: None,
                note_read_failed: false,
                workers: Vec::new(),
                requests: Vec::new(),
                pull_request: None,
                merge_tree: None,
                run_stall: None,
                has_proposal: false,
            }
        }

        /// Adds a pull request numbered 7 whose checks gave `checks`.
        fn with_checks(mut self, checks: CheckResult) -> Sample {
            self.pull_request = Some(PullRequestFact { number: 7, checks });
            self
        }

        /// Sets how the card's branch stands against its base.
        fn set_merge_tree(mut self, state: MergeTreeState) -> Sample {
            self.merge_tree = Some(state);
            self
        }

        /// Adds the worker `demo-9-impl`, at work or idle.
        fn with_worker(mut self, working: bool, tab_wait: Option<&'static str>) -> Sample {
            self.workers.push(WorkerFact {
                name: "demo-9-impl".to_owned(),
                working,
                status_line: None,
                tab_wait,
            });
            self
        }

        /// Runs `derive_card_state` on the sample.
        fn derive(&self) -> CardState {
            let all_keys = ["DEMO-1", "DEMO-2", "DEMO-3"]
                .map(|key| key.parse().unwrap())
                .into();
            let done_keys = ["DEMO-1".parse().unwrap()].into();
            let dropped_keys = ["DEMO-3".parse().unwrap()].into();
            derive_card_state(&CardFacts {
                listed: &self.listed,
                note: self.note.as_ref(),
                note_read_failed: self.note_read_failed,
                workers: &self.workers,
                requests: &self.requests,
                pull_request: self.pull_request.as_ref(),
                merge_tree: self.merge_tree.as_ref(),
                run_stall: self.run_stall,
                has_proposal: self.has_proposal,
                all_keys: &all_keys,
                done_keys: &done_keys,
                dropped_keys: &dropped_keys,
            })
        }

        /// Returns the sample's step and detail.
        fn derive_step(&self) -> (NextStep, Option<String>) {
            let state = self.derive();
            (state.next, state.next_detail)
        }
    }

    /// An Open Questions item with these lines under its question.
    fn make_item(number: u32, lines: &[&str]) -> OpenItem {
        OpenItem {
            number,
            asked: None,
            text: "Which name?".to_owned(),
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        }
    }

    /// A branch whose binary file `image.bin` conflicts with its base.
    fn make_binary_conflict() -> MergeTreeState {
        MergeTreeState::StructuralConflict {
            files: vec!["image.bin".into()],
            reason: "binary".to_owned(),
        }
    }

    /// A pending request, such as `app #7 merge`.
    fn make_request() -> SavedRequest {
        SavedRequest {
            id: "0016cd".to_owned(),
            state: "pending".to_owned(),
            is_open: true,
            may_be_open: true,
            changed: None,
            summary: "app #7 merge".to_owned(),
            source: RequestSource {
                pane_id: None,
                session_id: None,
            },
        }
    }

    /// A request comes before a question, and a question before a
    /// stall. A worker that files a merge request and then waits in
    /// its tab must show the approval, and a pick or a draft card's
    /// question is no step of the user's.
    #[test]
    fn derive_card_state_orders_owner_steps() {
        let pick = ["Pick: A", "- A: short", "- B: long"];
        let waiting = ["- A: short", "- B: long"];
        let asking = |stage: Stage| {
            let mut sample = Sample::new(stage);
            sample.listed.open_questions = vec![make_item(1, &pick), make_item(2, &waiting)];
            sample
        };
        let mut with_request = asking(Stage::Active).with_worker(false, Some("blocked"));
        with_request.requests.push(make_request());
        let mut picked = Sample::new(Stage::Active).with_worker(true, None);
        picked.listed.open_questions = vec![make_item(1, &pick)];
        let cases = [
            (
                "request-first",
                with_request,
                (NextStep::ApproveRequest, Some("app #7 merge")),
            ),
            (
                "question-before-stall",
                asking(Stage::Active).with_worker(false, Some("blocked")),
                (NextStep::AnswerQuestion, Some("Q2")),
            ),
            (
                "question",
                asking(Stage::Active).with_worker(true, None),
                (NextStep::AnswerQuestion, Some("Q2")),
            ),
            ("pick", picked, (NextStep::WaitWorker, None)),
            (
                "draft-question",
                asking(Stage::Draft),
                (NextStep::AddCriteria, None),
            ),
        ];

        for (name, sample, (next, detail)) in cases {
            let expected = (next, detail.map(str::to_owned));
            assert_eq!(sample.derive_step(), expected, "{name}");
        }
    }

    /// The order inside the in-review rule decides whether the card is
    /// the user's. A wrong order asks the user to review a pull request
    /// whose checks fail, whose worker still writes, or that only a
    /// stale hand-written line names.
    #[test]
    fn derive_card_state_orders_in_review_steps() {
        let in_review = || Sample::new(Stage::InReview);
        let with_written_step = |line: &str| {
            let mut sample = in_review();
            sample.note = Some(CardNote {
                next_step: Some(line.to_owned()),
                ..CardNote::default()
            });
            sample
        };
        let failing = in_review().with_checks(CheckResult::Fails);
        let cases = [
            (
                "fails",
                failing.with_worker(true, None),
                (NextStep::FixCi, Some("PR #7 fails")),
            ),
            (
                "worker-at-work",
                in_review()
                    .with_checks(CheckResult::Pass)
                    .with_worker(true, None),
                (NextStep::WaitWorker, None),
            ),
            (
                "no-checks-yet",
                in_review().with_checks(CheckResult::None),
                (NextStep::ReviewPr, Some("PR #7")),
            ),
            (
                "stale-written-step",
                with_written_step("review PR #6").with_checks(CheckResult::Pass),
                (NextStep::ReviewPr, Some("PR #7")),
            ),
            (
                "written-step",
                with_written_step("ask about the release"),
                (NextStep::ReviewPr, Some("ask about the release")),
            ),
            ("no-pull-request", in_review(), (NextStep::ReviewPr, None)),
            (
                "behind-idle-worker",
                in_review()
                    .with_checks(CheckResult::Pass)
                    .set_merge_tree(MergeTreeState::CleanBehind { commits: 3 })
                    .with_worker(false, None),
                (NextStep::ReviewPr, Some("PR #7, behind")),
            ),
            (
                "text-conflict",
                in_review()
                    .set_merge_tree(MergeTreeState::TextConflict {
                        files: vec!["one.txt".into(), "two.txt".into()],
                    })
                    .with_worker(true, None),
                (NextStep::RebasePr, Some("conflict (2 files)")),
            ),
            (
                "structural-before-fails",
                in_review()
                    .with_checks(CheckResult::Fails)
                    .set_merge_tree(make_binary_conflict()),
                (NextStep::ResolveConflict, Some("conflict (1 file), binary")),
            ),
        ];

        for (name, sample, (next, detail)) in cases {
            let expected = (next, detail.map(str::to_owned));
            assert_eq!(sample.derive_step(), expected, "{name}");
        }
    }

    /// The pickup queue trusts readiness. A card that waits on an
    /// unfinished or dropped card, or names a card that does not exist,
    /// must not read as ready to start.
    #[test]
    fn derive_card_state_reads_todo_readiness() {
        let todo = |depends_on: &[&str], has_criteria: bool| {
            let mut sample = Sample::new(Stage::Todo);
            sample.listed.depends_on = depends_on.iter().map(|key| (*key).to_owned()).collect();
            sample.listed.has_criteria = has_criteria;
            sample
        };
        let waiting_on = |key: &str| Readiness::WaitingOn(key.to_owned());
        let cases = [
            (
                "ready",
                todo(&[], true),
                (Readiness::Ready, NextStep::PickUp, None, false),
            ),
            (
                "dependency-done",
                todo(&["DEMO-1"], true),
                (Readiness::Ready, NextStep::PickUp, None, false),
            ),
            (
                "dependency-open",
                todo(&["DEMO-1", "DEMO-2"], true),
                (
                    waiting_on("DEMO-2"),
                    NextStep::WaitCard,
                    Some("waits on DEMO-2"),
                    false,
                ),
            ),
            (
                "no-criteria",
                todo(&[], false),
                (Readiness::NeedsCriteria, NextStep::AddCriteria, None, false),
            ),
            (
                "unknown-card",
                todo(&["DEMO-77"], true),
                (
                    waiting_on("DEMO-77"),
                    NextStep::CheckStalled,
                    Some("depends on unknown card DEMO-77"),
                    true,
                ),
            ),
            (
                "dropped-card",
                todo(&["DEMO-1", "DEMO-3"], true),
                (
                    waiting_on("DEMO-3"),
                    NextStep::CheckStalled,
                    Some("depends on dropped card DEMO-3"),
                    true,
                ),
            ),
        ];

        for (name, sample, (readiness, next, detail, needs_owner)) in cases {
            let state = sample.derive();

            let found = (
                state.readiness,
                state.next,
                state.next_detail,
                state.needs_owner,
            );
            let expected = (readiness, next, detail.map(str::to_owned), needs_owner);
            assert_eq!(found, expected, "{name}");
        }
    }

    /// A card whose note cannot be read, a worker that waits in its tab
    /// and a stalled run are the user's to look at. Without the stall
    /// rule such a card reads as an agent's turn.
    #[test]
    fn derive_card_state_gives_stalls_to_owner() {
        let mut unreadable = Sample::new(Stage::Active).with_worker(true, None);
        unreadable.note_read_failed = true;
        let mut in_stalled_run = Sample::new(Stage::Todo);
        in_stalled_run.run_stall = Some("not started");
        let cases = [
            ("unreadable", unreadable, "card unreadable"),
            (
                "tab-wait",
                Sample::new(Stage::Active).with_worker(false, Some("blocked")),
                "demo-9-impl blocked",
            ),
            (
                "stalled-run",
                in_stalled_run,
                "auto run stalled, not started",
            ),
        ];

        for (name, sample, detail) in cases {
            let expected = (NextStep::CheckStalled, Some(detail.to_owned()));
            assert_eq!(sample.derive_step(), expected, "{name}");
        }
    }

    /// Each stage has one step of its own when no request, question or
    /// stall comes first. A wrong one has the hub wait on a worker that
    /// does not exist, or start one for a card that has one.
    #[test]
    fn derive_card_state_gives_each_stage_step() {
        let mut draft_with_proposal = Sample::new(Stage::Draft);
        draft_with_proposal.has_proposal = true;
        let cases = [
            (
                "active-no-worker",
                Sample::new(Stage::Active),
                (NextStep::StartWorker, None),
            ),
            (
                "active-idle-worker",
                Sample::new(Stage::Active).with_worker(false, None),
                (NextStep::WaitWorker, None),
            ),
            (
                "active-structural",
                Sample::new(Stage::Active)
                    .with_worker(false, None)
                    .set_merge_tree(make_binary_conflict()),
                (NextStep::ResolveConflict, Some("conflict (1 file), binary")),
            ),
            (
                "blocked",
                Sample::new(Stage::Blocked),
                (NextStep::WaitExternal, None),
            ),
            (
                "draft",
                Sample::new(Stage::Draft),
                (NextStep::AddCriteria, None),
            ),
            (
                "draft-proposal",
                draft_with_proposal,
                (NextStep::ReviewRefinement, Some("review in /qg")),
            ),
        ];

        for (name, sample, (next, detail)) in cases {
            let expected = (next, detail.map(str::to_owned));
            assert_eq!(sample.derive_step(), expected, "{name}");
        }
    }

    /// The summary is a worker's first status line with text, and a
    /// criterion only for a todo card. Any other pick shows the user a
    /// line about work that no session does.
    #[test]
    fn derive_card_state_picks_work_summary() {
        let summarize = |stage: Stage, status_lines: &[&str]| {
            let mut sample = Sample::new(stage);
            sample.listed.first_criterion = "Uploads retry twice".to_owned();
            for line in status_lines {
                sample = sample.with_worker(true, None);
                let worker = sample.workers.last_mut().unwrap();
                worker.status_line = Some((*line).to_owned());
            }
            sample.derive().work_summary
        };

        let from_status_line = summarize(Stage::Todo, &["", "PR 2 of 4 in review"]);
        let from_criterion = summarize(Stage::Todo, &[]);
        let of_active_card = summarize(Stage::Active, &[""]);

        assert_eq!(from_status_line.as_deref(), Some("PR 2 of 4 in review"));
        assert_eq!(from_criterion.as_deref(), Some("Uploads retry twice"));
        assert_eq!(of_active_card, None);
    }

    /// The Pi hub reads these words and shows the user's steps first.
    /// A changed word or owner flag makes an older reader show a card
    /// under the wrong heading.
    #[test]
    fn next_step_words_and_owners_stay_fixed() {
        let cases = [
            (NextStep::ApproveRequest, "approve_request", true),
            (NextStep::AnswerQuestion, "answer_question", true),
            (NextStep::CheckStalled, "check_stalled", true),
            (NextStep::ResolveConflict, "resolve_conflict", true),
            (NextStep::ReapproveCard, "reapprove_card", true),
            (NextStep::ReviewRefinement, "review_refinement", true),
            (NextStep::ReviewPr, "review_pr", true),
            (NextStep::FixCi, "fix_ci", false),
            (NextStep::RebasePr, "rebase_pr", false),
            (NextStep::WaitWorker, "wait_worker", false),
            (NextStep::StartWorker, "start_worker", false),
            (NextStep::PickUp, "pick_up", false),
            (NextStep::WaitCard, "wait_card", false),
            (NextStep::AddCriteria, "add_criteria", false),
            (NextStep::WaitExternal, "wait_external", false),
        ];

        for (step, word, needs_owner) in cases {
            assert_eq!((step.as_word(), step.needs_owner()), (word, needs_owner));
        }
    }

    /// Readers match on these words too. A changed word hides a card
    /// from each reader that lists cards by readiness.
    #[test]
    fn readiness_words_stay_fixed() {
        let cases = [
            (Readiness::Ready, "ready"),
            (Readiness::WaitingOn("DEMO-2".to_owned()), "waiting_on"),
            (Readiness::NeedsCriteria, "needs_criteria"),
            (Readiness::InProgress, "in_progress"),
            (Readiness::InReview, "in_review"),
            (Readiness::BlockedExternal, "blocked_external"),
        ];

        for (readiness, word) in cases {
            assert_eq!(readiness.as_word(), word);
        }
    }
}
