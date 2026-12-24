//! Prints `hub board --json`, one board read trimmed to what the Pi
//! hub's board strip and answer screen show. It reads through
//! `read_board_reading`, as `print_board` does, and takes each count from the
//! code that draws the board's headings, so the two never disagree.
//! Read `print_board_json` first.

use std::cmp::Reverse;
use std::io;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;

use super::control::wrap_output_error;
use super::draw::{count_active, count_failing_prs, count_in_review};
use super::groups::{self, Group};
use super::queue::{BoardReading, Hubs, read_board_reading};
use super::since;
use crate::commands::Outcome;
use crate::shared::away::{self, SavedTime};
use crate::shared::questions::{
    ChoiceLine, OpenQuestion, find_recommended, format_held_note, split_question,
};
use crate::shared::{HubError, Tools};

/// How many events the reply holds, newest first.
const EVENT_COUNT: usize = 5;

/// The whole reply, printed as one JSON object on one line.
#[derive(Debug, Serialize)]
struct BoardJson {
    /// The time of the read, such as `15:06`.
    read_at: String,
    /// The count WAITING ON YOU's heading shows. It counts rows, not
    /// questions. Each card with a question or a waiting session is one
    /// row, and so is each waiting session with no card. The strip
    /// does not show it. It stays for a Pi hub started before an
    /// install, whose older regent rejects a reply without it.
    waiting_count: usize,
    /// Every waiting question, newest asked first, undated last.
    questions: Vec<QuestionJson>,
    /// Each session that waits on the user in its tab, by name, as
    /// `BoardReading.waiting` holds them. The strip counts them beside the
    /// questions.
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
) -> Result<Outcome, HubError> {
    let queue = read_board_reading(tools, hubs, time_zone)?;
    let away_since = away::read_away(tools.state_folder).state.since;
    let line = serde_json::to_string(&build_board_json(&queue, away_since))
        .map_err(|error| wrap_output_error(io::Error::from(error)))?;
    Ok(Outcome::from_line(line))
}

/// Returns the trimmed read of `queue`.
fn build_board_json(queue: &BoardReading, away_since: Option<SavedTime>) -> BoardJson {
    let groups = groups::build_groups(queue);
    let waiting_count = groups
        .iter()
        .find(|(group, _)| *group == Group::NeedsYou)
        .map_or(0, |(_, items)| items.len());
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
    BoardJson {
        read_at: queue.read_at.clone(),
        waiting_count,
        questions: questions
            .into_iter()
            .map(|question| build_question(queue, question))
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
    }
}

/// Returns one question with its lines split into parts and its card's
/// title from `queue.cards`. A held pick's `Went ahead on` line goes
/// first in `text`.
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
