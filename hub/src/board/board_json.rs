//! Prints `hub board --json` for the Pi hub. It is one board read
//! trimmed to what the Pi hub's board strip and answer screen show.
//! Read `print_board_json` first, which reads through
//! `read_board_reading` and takes each count from the code that draws
//! the board's headings, so the JSON and the board never disagree.
//! Each card's next step comes from the state the read worked out, as
//! the card details page prints it.
//! `read_card_state_lines` gives one card's state to `hub timeline`.

use std::cmp::Reverse;
use std::io;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;

use super::card_state::{CardState, Readiness};
use super::control::wrap_output_error;
use super::draw::{count_active, count_failing_prs, count_in_review};
use super::groups;
use super::queue::{
    ApprovalLine, BoardReading, CardLine, Hubs, read_board_reading, read_reading_with_cards,
};
use super::since;
use crate::decisions::questions::{
    ChoiceLine, OpenQuestion, find_recommended, format_held_note, split_question,
};
use crate::decisions::waits::{SessionWait, Wait, WaitKind};
use crate::external::cards::{CardKey, Stage};
use crate::presence::away_file::{self, SavedTime};
use crate::shared::Outcome;
use crate::shared::{HubError, Tools};

/// How many events the reply holds, newest first.
const EVENT_COUNT: usize = 5;

/// How many todo cards the reply lists unless `--todo` asks for all.
const TODO_LIMIT: usize = 20;

/// The whole reply, printed as one JSON object on one line.
#[derive(Debug, Serialize)]
struct BoardJson {
    /// The time of the read, such as `15:06`.
    read_at: String,
    /// The length of `waits`, which the sidebar count and the first
    /// line of `hub waiting` show too.
    waiting_count: usize,
    /// Everything that waits on the user, in list order.
    waits: Vec<Wait>,
    /// Every waiting question, newest asked first, undated last.
    questions: Vec<QuestionJson>,
    /// Each saved session question, oldest first, which `/q` answers
    /// through `hub answer --wait`.
    session_questions: Vec<SessionQuestionJson>,
    /// Each session that waits on the user in its tab, by name, as
    /// `BoardReading.waiting` holds them. The strip counts them in
    /// `waiting_count`, not on their own.
    waiting_sessions: Vec<SessionJson>,
    active: ActiveJson,
    in_review: ReviewJson,
    /// SINCE YOU LEFT's newest rows over all events, not only those
    /// since the user's last visit.
    events: Vec<EventJson>,
    /// Fault rows, such as `hub watcher stopped`, then failed reads,
    /// such as `questions: card: no default vault`.
    problems: Vec<String>,
    /// The `since` of `away.json` as saved, such as
    /// `2026-12-14T17:51:00+00:00`, or `null` while the user is here.
    away_since: Option<SavedTime>,
    /// Every approval request that waits for the user's yes or no.
    pending_approvals: Vec<ApprovalJson>,
    todo: TodoJson,
    blocked_count: usize,
    draft_count: usize,
    /// The number of `proposal` waits in `waits`.
    proposals_count: usize,
    /// Each active and in-review card, then the todo cards that
    /// `todo.items` names, in that order.
    cards: Vec<CardJson>,
}

/// One pending approval request, such as ref `A0016cd` with summary
/// `app #20 merge`. It copies `ApprovalLine` only to print `reference`
/// as `ref`.
#[derive(Debug, Serialize)]
struct ApprovalJson {
    /// The short name `hub requests` prints for it.
    #[serde(rename = "ref")]
    reference: String,
    id: String,
    summary: String,
    /// `None` when the session that filed it no longer runs.
    session: Option<String>,
    /// Such as `3h12m`, or `None` when no time of the request's last
    /// change can be read.
    time_left: Option<String>,
}

/// Counts over every todo card, and the keys of the ones `cards`
/// lists.
#[derive(Debug, Serialize)]
struct TodoJson {
    count: usize,
    /// How many have the readiness `ready`, which means criteria and
    /// no open `depends_on`. An open question does not lower it.
    ready: usize,
    /// How many the user put in the pickup queue. No queue exists yet,
    /// so it is always 0.
    queued: usize,
    /// Ready cards first, then the others, each in `card list` order.
    items: Vec<String>,
}

/// One card's state, such as readiness `in_review` with next
/// `fix_ci` and detail `PR #336 fails`.
#[derive(Debug, Serialize)]
struct CardJson {
    key: String,
    project: String,
    title: String,
    /// `card`'s word for the stage, such as `in-review`.
    stage: &'static str,
    /// One of the fixed words `Readiness::as_word` gives.
    readiness: &'static str,
    /// The key or text of `depends_on` that this card waits on, only
    /// with readiness `waiting_on`.
    waiting_on: Option<String>,
    /// One of the fixed words `NextStep::as_word` gives.
    next: &'static str,
    next_detail: Option<String>,
    /// True when the next step is the user's to do.
    needs_owner: bool,
    work_summary: Option<String>,
    /// How the card's branch stands against its base, as `behind` or
    /// `conflict (2 files)`. `None` when the branch is up to date or
    /// the read did not check it.
    merge_tree: Option<String>,
}

/// One waiting question.
#[derive(Debug, Serialize)]
struct QuestionJson {
    key: String,
    /// The card's title, or empty when the board does not list the card.
    card_title: String,
    /// The card's own Q number, which `hub answer KEY Qn` takes.
    card_number: u32,
    title: String,
    text: Vec<String>,
    choices: Vec<ChoiceLine>,
    /// The label the `Recommended:` line names, or `None` when it names
    /// no choice.
    recommended: Option<String>,
    recommended_why: String,
    if_no_reply: Option<String>,
    asked_on: Option<Date>,
}

/// One question a session asked with `hub ask --session`, such as
/// `sq:7` from `docs-fix`, split as a card question is.
#[derive(Debug, Serialize)]
struct SessionQuestionJson {
    id: String,
    session: String,
    title: String,
    text: Vec<String>,
    choices: Vec<ChoiceLine>,
    recommended: Option<String>,
    recommended_why: String,
    if_no_reply: Option<String>,
}

/// One session that waits in its tab, such as name `docs-fix` with why
/// `blocked`.
#[derive(Debug, Serialize)]
struct SessionJson {
    name: String,
    why: String,
}

/// The ACTIVE heading's numbers.
#[derive(Debug, Serialize)]
struct ActiveJson {
    count: usize,
    /// `None` when `card board` failed.
    limit: Option<u32>,
    working: usize,
}

/// The IN REVIEW heading's numbers.
#[derive(Debug, Serialize)]
struct ReviewJson {
    count: usize,
    /// `None` when `card board` failed.
    limit: Option<u32>,
    /// Listed pull requests whose checks fail, whether or not their
    /// cards are in review.
    failing: usize,
}

/// One card's newest event, such as time `15:05` and text
/// `DEMO-118 Faster search: report`.
#[derive(Debug, Serialize)]
struct EventJson {
    time: String,
    text: String,
}

/// Reads the board once and returns the trimmed read as one JSON line.
/// It lists the first `TODO_LIMIT` todo cards, or all of them when
/// `every_todo` is set.
///
/// # Errors
///
/// `HubError::Herdr` when Herdr cannot list the agents, and
/// `HubError::File` when a run folder file cannot be read, as
/// `print_board` gives them. A failed `card` call becomes a line in
/// `problems` instead.
pub fn print_board_json(
    tools: &Tools<'_>,
    hubs: &Hubs,
    time_zone: &TimeZone,
    every_todo: bool,
) -> Result<Outcome, HubError> {
    let queue = read_board_reading(tools, hubs, time_zone)?;
    let away_since = away_file::read_away(tools.state_folder).state.since;
    let reply = build_board_json(&queue, away_since, every_todo);
    let line =
        serde_json::to_string(&reply).map_err(|error| wrap_output_error(io::Error::from(error)))?;
    Ok(Outcome::from_line(line))
}

/// One card's state in the board's words, which `hub timeline` prints
/// before the card's history.
pub(crate) struct CardStateLines {
    /// Such as `state: in_review, next: fix_ci (PR #2 fails)`.
    pub text: String,
    /// `{"state":CARD}`, where CARD is the object `cards` holds for a
    /// card in `hub board --json`.
    pub json: String,
}

/// Reads the board as `print_board_json` does, over every running
/// hub, and returns the state of the card `key`. `None` for a card the
/// board does not show, such as a done one.
///
/// # Errors
///
/// `HubError::Card` when `card list` fails, and otherwise as
/// `print_board_json`.
pub(crate) fn read_card_state_lines(
    tools: &Tools<'_>,
    key: &CardKey,
    time_zone: &TimeZone,
) -> Result<Option<CardStateLines>, HubError> {
    let hubs = Hubs::Live(tools.runs_folder.to_owned());
    // The board read turns a failed `card list` into a problem line and
    // no cards, which would read as a done card, so this call lists the
    // cards itself and fails.
    let listed = tools
        .cards
        .list_cards_and_skipped()
        .map_err(HubError::Card)?;
    let queue = read_reading_with_cards(tools, &hubs, time_zone, Some(Ok(listed)))?;
    let card = queue.cards.iter().find(|card| card.key == *key);
    Ok(card.and_then(|card| describe_card_state(&queue, card)))
}

/// Returns the card's state as text and as JSON, or `None` for a card
/// without one, which a fresh read never holds.
fn describe_card_state(queue: &BoardReading, card: &CardLine) -> Option<CardStateLines> {
    let state = card.state.as_ref()?;
    let card_json = build_card(queue, card)?;
    let readiness = state.readiness.as_word();
    let next_step = groups::format_next_step(state);
    Some(CardStateLines {
        text: format!("state: {readiness}, {next_step}"),
        json: serde_json::json!({ "state": card_json }).to_string(),
    })
}

/// Returns the trimmed read of `queue`.
fn build_board_json(
    queue: &BoardReading,
    away_since: Option<SavedTime>,
    every_todo: bool,
) -> BoardJson {
    let groups = groups::build_groups(queue);
    let mut questions: Vec<&OpenQuestion> = queue.questions.iter().collect();
    // `read_board_reading` puts the oldest first. A stable sort keeps the key
    // and number order of questions asked on one day.
    questions.sort_by_key(|question| (question.asked_on.is_none(), Reverse(question.asked_on)));
    let (active, working) = count_active(&groups, queue.board.as_ref());
    let events = since::group_events_by_card(&queue.events, &queue.card_keys)
        .into_iter()
        .take(EVENT_COUNT)
        .map(|row| {
            let newest = row.events[0];
            EventJson {
                time: newest.time.clone(),
                text: format!(
                    "{}: {}",
                    row.describe_card(&queue.cards),
                    since::describe_event(newest)
                ),
            }
        })
        .collect();
    let (todo, todo_cards) = list_todo_cards(&queue.cards, every_todo);
    let in_work = queue
        .cards
        .iter()
        .filter(|card| matches!(card.stage, Stage::Active | Stage::InReview));
    let count_stage = |stage: Stage| {
        queue
            .cards
            .iter()
            .filter(|card| card.stage == stage)
            .count()
    };
    let proposal_waits = queue
        .waits
        .iter()
        .filter(|wait| wait.kind == WaitKind::Proposal);
    BoardJson {
        read_at: queue.read_at.clone(),
        waiting_count: queue.waits.len(),
        waits: queue.waits.clone(),
        questions: questions
            .into_iter()
            .map(|question| build_question(queue, question))
            .collect(),
        session_questions: queue
            .session_questions
            .iter()
            .map(build_session_question)
            .collect(),
        waiting_sessions: queue
            .waiting
            .iter()
            .map(|session| SessionJson {
                name: session.name.clone(),
                why: session.why.clone(),
            })
            .collect(),
        active: ActiveJson {
            count: active,
            limit: queue.board.as_ref().map(|board| board.active_limit),
            working,
        },
        in_review: ReviewJson {
            count: count_in_review(&groups),
            limit: queue.board.as_ref().map(|board| board.in_review_limit),
            failing: count_failing_prs(Some(queue)),
        },
        events,
        problems: queue.problems.clone(),
        away_since,
        pending_approvals: queue.approvals.iter().map(build_approval).collect(),
        todo,
        blocked_count: count_stage(Stage::Blocked),
        draft_count: count_stage(Stage::Draft),
        proposals_count: proposal_waits.count(),
        cards: in_work
            .chain(todo_cards)
            .filter_map(|card| build_card(queue, card))
            .collect(),
    }
}

/// Returns the todo counts and the todo cards the reply lists, ready
/// cards first. It lists `TODO_LIMIT` of them unless `every_todo` is
/// set, while the counts cover them all.
fn list_todo_cards(cards: &[CardLine], every_todo: bool) -> (TodoJson, Vec<&CardLine>) {
    let is_ready = |card: &&CardLine| {
        matches!(
            &card.state,
            Some(CardState {
                readiness: Readiness::Ready,
                ..
            })
        )
    };
    let todo_cards = cards.iter().filter(|card| card.stage == Stage::Todo);
    let (ready, others): (Vec<&CardLine>, Vec<&CardLine>) = todo_cards.partition(is_ready);
    let count = ready.len() + others.len();
    let ready_count = ready.len();
    let limit = if every_todo { count } else { TODO_LIMIT };
    let listed: Vec<&CardLine> = ready.into_iter().chain(others).take(limit).collect();
    let todo = TodoJson {
        count,
        ready: ready_count,
        queued: 0,
        items: listed
            .iter()
            .map(|card| card.key.as_str().to_owned())
            .collect(),
    };
    (todo, listed)
}

/// Returns one pending request as the reply prints it.
fn build_approval(approval: &ApprovalLine) -> ApprovalJson {
    ApprovalJson {
        reference: approval.reference.clone(),
        id: approval.id.clone(),
        summary: approval.summary.clone(),
        session: approval.session.clone(),
        time_left: approval.time_left.clone(),
    }
}

/// Returns one card with its state in the reply's fixed words, or
/// `None` for a card without a state, which a fresh read never holds.
fn build_card(queue: &BoardReading, card: &CardLine) -> Option<CardJson> {
    let state = card.state.as_ref()?;
    let base_check = queue.base_checks.get(&card.key);
    let waiting_on = match &state.readiness {
        Readiness::WaitingOn(key) => Some(key.clone()),
        _ => None,
    };
    Some(CardJson {
        key: card.key.as_str().to_owned(),
        project: card.project.clone(),
        title: card.title.clone(),
        stage: card.stage.as_str(),
        readiness: state.readiness.as_word(),
        waiting_on,
        next: state.next.as_word(),
        next_detail: state.next_detail.clone(),
        needs_owner: state.needs_owner,
        work_summary: state.work_summary.clone(),
        merge_tree: base_check.and_then(|check| check.state.format_words()),
    })
}

/// Returns one question with its lines split into parts and its card's
/// title from `queue.cards`. The line `format_held_note` makes for an
/// item with a `Held:` line goes first in `text`.
fn build_question(queue: &BoardReading, question: &OpenQuestion) -> QuestionJson {
    let mut parts = split_question(&question.lines);
    if let Some(note) = format_held_note(&parts) {
        parts.text.insert(0, note);
    }
    let (recommended, recommended_why) = match &parts.recommended_line {
        Some(line) => find_recommended(line, &parts.choices),
        None => (None, String::new()),
    };
    let card_title = queue
        .cards
        .iter()
        .find(|card| card.key == question.key)
        .map(|card| card.title.clone())
        .unwrap_or_default();
    QuestionJson {
        key: question.key.as_str().to_owned(),
        card_title,
        card_number: question.number,
        title: question.title.clone(),
        text: parts.text,
        choices: parts.choices,
        recommended,
        recommended_why,
        if_no_reply: parts.if_no_reply,
        asked_on: question.asked_on,
    }
}

/// Returns one saved session question with its lines split into parts,
/// as `build_question` splits a card question.
fn build_session_question(record: &SessionWait) -> SessionQuestionJson {
    let parts = split_question(&record.list_question_lines());
    let (recommended, recommended_why) = match &parts.recommended_line {
        Some(line) => find_recommended(line, &parts.choices),
        None => (None, String::new()),
    };
    SessionQuestionJson {
        id: record.id.clone(),
        session: record.session.clone(),
        title: record.text.clone(),
        text: parts.text,
        choices: parts.choices,
        recommended,
        recommended_why,
        if_no_reply: parts.if_no_reply,
    }
}
