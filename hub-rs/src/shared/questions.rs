//! Reads the questions that wait on the user from the cards. Each one
//! is an Open Questions item on a card in `LISTED_STAGES`, which
//! `card` numbers and dates. `split_question` splits an item's lines
//! into the text, choices and fields the user reads, for `hub ask`,
//! `hub answer` and `hub board --json` alike.

use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::external::cards::{CardError, CardKey, Cards, Stage};
use crate::external::opencode::{OpenCodeDb, OpenCodeError};
use crate::shared::messages::SEND_PREFIX;
use crate::watch::PROD_PREFIX;

/// How hubs and the watch started their messages before `SEND_PREFIX`,
/// such as `From the hub: ...`, `From auto-hub-6. ...` or `Your
/// context is about 168k. ...`. Older sessions still hold them.
static OLD_AGENT_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:From (?:the hub|\S+-hub-\d+)\b|Your context is about )").unwrap()
});

/// The stages whose cards' Open Questions items wait on the user.
/// Draft cards are the user's backlog, so their questions wait until
/// the card is released. A done or dropped card needs nothing more.
pub(crate) const LISTED_STAGES: [Stage; 4] =
    [Stage::Todo, Stage::Active, Stage::InReview, Stage::Blocked];

/// The line that names the choice the asker recommends.
pub(crate) const RECOMMENDED: &str = "Recommended:";

/// The line that says what happens when the user never answers.
pub(crate) const IF_NO_REPLY: &str = "If no reply:";

/// The optional line that names what the question waits on.
const DEPENDS_ON: &str = "Depends on:";

/// The fields a question may end with. `hub ask` requires the first
/// two.
pub(crate) const FIELDS: [&str; 3] = [RECOMMENDED, IF_NO_REPLY, DEPENDS_ON];

/// One Open Questions item that waits on the user.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct OpenQuestion {
    pub key: CardKey,
    /// The card's project, such as `DevEnv`.
    pub project: String,
    /// The item's Q number, which stays until the item is answered.
    pub number: u32,
    /// The item's first line, after its `Q3 asked 2026-11-25: ` head.
    pub title: String,
    /// The item's later lines, such as its choices.
    pub lines: Vec<String>,
    /// The card's OpenCode session IDs, oldest first.
    pub sessions: Vec<String>,
    /// The day the item was asked, or `None` for an item typed by hand.
    pub asked_on: Option<Date>,
}

/// One choice of a question, from a line such as `- A: delete them`.
#[derive(Debug, Serialize)]
pub(crate) struct ChoiceLine {
    /// The label as written, such as `A` or `1`.
    pub label: String,
    /// The text after the label, with continuation lines joined by
    /// spaces.
    pub text: String,
}

/// A question's later lines, split into what the user reads and picks.
#[derive(Debug, Default)]
pub(crate) struct QuestionParts {
    /// Lines that are neither choices nor fields, in order.
    pub text: Vec<String>,
    pub choices: Vec<ChoiceLine>,
    /// The rest of the `Recommended:` line, such as `B, since ...`.
    pub recommended_line: Option<String>,
    /// The rest of the `If no reply:` line.
    pub if_no_reply: Option<String>,
}

/// The part of `QuestionParts` a line went to, so a continuation line
/// below it joins the same part. `Depends on:` lines are dropped.
#[derive(Clone, Copy)]
enum Part {
    Text,
    Choice,
    Recommended,
    IfNoReply,
    DependsOn,
}

impl OpenQuestion {
    /// Returns the key and Q number that name the item, such as
    /// `DEMO-516 Q3`.
    pub(crate) fn format_id(&self) -> String {
        format!("{} Q{}", self.key.as_str(), self.number)
    }

    /// Returns the key, Q number and date, such as
    /// `DEMO-516 Q3, asked 2026-11-25` or `DEMO-516 Q3, undated`.
    pub(crate) fn format_label(&self) -> String {
        match self.asked_on {
            Some(date) => format!("{}, asked {date}", self.format_id()),
            None => format!("{}, undated", self.format_id()),
        }
    }
}

/// Returns every Open Questions item on cards in `LISTED_STAGES`, from
/// one `card list` call. The oldest comes first, items asked on one
/// day go in key and number order, and undated items come last.
///
/// # Errors
///
/// The `card` failure, so no caller shows a partial list as all that
/// waits.
pub(crate) fn read_open_questions(cards: &dyn Cards) -> Result<Vec<OpenQuestion>, CardError> {
    let mut questions = Vec::new();
    for card in cards.list_cards()? {
        if !LISTED_STAGES.contains(&card.stage) {
            continue;
        }
        for item in card.open_questions {
            questions.push(OpenQuestion {
                key: card.key.clone(),
                project: card.project.clone(),
                number: item.number,
                title: item.text,
                lines: item.lines,
                sessions: card.sessions.clone(),
                asked_on: item.asked,
            });
        }
    }
    questions.sort_by_key(|question| {
        // `None` sorts before every date, so this puts undated items last.
        let undated = question.asked_on.is_none();
        (
            undated,
            question.asked_on,
            question.key.clone(),
            question.number,
        )
    });
    Ok(questions)
}

/// Returns each of the question's sessions where a person typed a
/// message on or after the day it was asked, with the newest such
/// message's time. The user may have answered there, so the hub reads
/// that pane before it asks again. Messages that start like the hub's
/// or the watch's, now or in older builds, are not a person's. The
/// item gives only the day, so a message typed earlier that day counts
/// too.
///
/// # Errors
///
/// The first OpenCode read that fails.
pub(crate) fn find_typed_since_asked(
    opencode: &OpenCodeDb,
    question: &OpenQuestion,
    time_zone: &TimeZone,
) -> Result<Vec<(String, Timestamp)>, OpenCodeError> {
    let Some(since) = question
        .asked_on
        .and_then(|date| date.to_zoned(time_zone.clone()).ok())
    else {
        return Ok(Vec::new());
    };
    let mut typed = Vec::new();
    for session in &question.sessions {
        let newest = opencode
            .read_user_messages_since(session, since.timestamp())?
            .into_iter()
            .filter(|message| {
                !message.text.trim().is_empty()
                    && !message.text.starts_with(SEND_PREFIX)
                    && !message.text.starts_with(PROD_PREFIX)
                    && !OLD_AGENT_TEXT.is_match(&message.text)
            })
            .map(|message| message.at)
            .max();
        typed.extend(newest.map(|at| (session.clone(), at)));
    }
    Ok(typed)
}

/// Splits a question's later lines, such as `OpenQuestion::lines`,
/// into parts. A line that starts with a space carries on the line
/// above it, as `hub ask` reads a question file. A `- ` line with no
/// label, such as `- see the PR first`, stays in `text`.
pub(crate) fn split_question(lines: &[String]) -> QuestionParts {
    let mut parts = QuestionParts::default();
    let mut last = None;
    for line in lines {
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        if line.starts_with(' ')
            && let Some(part) = last
        {
            parts.append_to_part(part, text);
            continue;
        }
        last = Some(parts.add_line(text));
    }
    parts
}

/// Returns the label `recommended_line` names, as its choice writes
/// it, and the words after the label, such as `(Some("B"), "since you
/// read the tables")` from `b, since you read the tables`. The label
/// is the line's first word, cut at the first comma, space, period,
/// colon or `)`, and matches a choice's label in any letter case. When
/// it matches none, the label is `None` and the words are the whole
/// line.
pub(crate) fn find_recommended(
    recommended_line: &str,
    choices: &[ChoiceLine],
) -> (Option<String>, String) {
    const LABEL_ENDS: [char; 5] = [',', ' ', '.', ':', ')'];
    let line = recommended_line.trim();
    let (first_word, rest) = line.split_at(line.find(LABEL_ENDS).unwrap_or(line.len()));
    let found = choices
        .iter()
        .find(|choice| choice.label.eq_ignore_ascii_case(first_word));
    match found {
        Some(choice) => (
            Some(choice.label.clone()),
            rest.trim_start_matches(LABEL_ENDS).to_owned(),
        ),
        None => (None, line.to_owned()),
    }
}

impl QuestionParts {
    /// Puts one line that starts a part where it belongs, and returns
    /// that part.
    fn add_line(&mut self, line: &str) -> Part {
        if let Some(choice) = parse_choice(line) {
            self.choices.push(choice);
            Part::Choice
        } else if let Some(rest) = line.strip_prefix(RECOMMENDED) {
            self.recommended_line = Some(rest.trim().to_owned());
            Part::Recommended
        } else if let Some(rest) = line.strip_prefix(IF_NO_REPLY) {
            self.if_no_reply = Some(rest.trim().to_owned());
            Part::IfNoReply
        } else if line.starts_with(DEPENDS_ON) {
            Part::DependsOn
        } else {
            self.text.push(line.to_owned());
            Part::Text
        }
    }

    /// Adds a continuation line's words to the end of `part`.
    fn append_to_part(&mut self, part: Part, words: &str) {
        let target = match part {
            Part::Text => self.text.last_mut(),
            Part::Choice => self.choices.last_mut().map(|choice| &mut choice.text),
            Part::Recommended => self.recommended_line.as_mut(),
            Part::IfNoReply => self.if_no_reply.as_mut(),
            Part::DependsOn => None,
        };
        if let Some(target) = target {
            if !target.is_empty() {
                target.push(' ');
            }
            target.push_str(words);
        }
    }
}

/// Returns the choice in `line`, such as `- A: text` or `- 1) text`.
/// A choice is `- `, then a label of ASCII letters and digits, then
/// `.`, `:` or `)`. Any other line, such as `- a note`, gives `None`.
fn parse_choice(line: &str) -> Option<ChoiceLine> {
    let rest = line.strip_prefix("- ")?;
    let label_end = rest.find(|letter: char| !letter.is_ascii_alphanumeric())?;
    let (label, after) = rest.split_at(label_end);
    let text = after.strip_prefix(['.', ':', ')'])?;
    if label.is_empty() {
        return None;
    }
    Some(ChoiceLine {
        label: label.to_owned(),
        text: text.trim().to_owned(),
    })
}
