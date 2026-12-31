//! Reads the Open Questions items on cards in `LISTED_STAGES`. A pick
//! is an item whose work went on with one choice before the user
//! answered, and `ItemState` tells picks from questions. `card` numbers
//! and dates each item. `split_question` splits an item's lines into
//! the text, choices and fields the user reads, for `hub ask`,
//! `hub answer` and `hub board --json` alike.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::external::cards::{CardError, CardKey, Cards, ListedCard, Stage};
use crate::external::programs::{Program, ProgramError};
use crate::history::typed_text::is_typed_by_user;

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

/// Starts the line that names the choice the work went on with.
pub(crate) const PICK: &str = "Pick:";

/// Starts the line that makes a pick a held pick. The line names the
/// parts of the pick's work that still wait for the user. A
/// `card edit` or a hand edit puts it on a pick. On a question with no
/// `Pick:` line, it names why the question can never become a pick,
/// such as `merge`, and `hub ask --wait` adds it.
pub(crate) const HELD: &str = "Held:";

/// The starts of an item's field lines, which `hub ask` does not count
/// as the question itself. `hub ask` requires the first two.
pub(crate) const FIELDS: [&str; 5] = [RECOMMENDED, IF_NO_REPLY, DEPENDS_ON, PICK, HELD];

/// How far an Open Questions item's work goes on before the user
/// answers, read from the `Pick:` and `Held:` lines right under its
/// title. An item whose `Pick:` line names no choice, or that has
/// `Held:` and no `Pick:`, is a `Question`, so it waits.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ItemState {
    /// No `Pick:` line that names a choice. The work waits.
    Question,
    /// A `Pick:` line and no `Held:` line. The work goes on with `choice`.
    Pick { choice: String },
    /// Both lines. The work went ahead on `choice`, and the parts that
    /// `held` names wait for the user.
    HeldPick { choice: String, held: String },
}

/// One Open Questions item on a card in `LISTED_STAGES`, a question or a pick.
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

/// A question's later lines, split into the parts `hub` reads.
#[derive(Debug, Default)]
pub(crate) struct QuestionParts {
    /// Lines that are neither choices nor fields, in order.
    pub text: Vec<String>,
    pub choices: Vec<ChoiceLine>,
    /// The rest of the `Recommended:` line, such as `B, since ...`.
    pub recommended_line: Option<String>,
    /// The rest of the `If no reply:` line.
    pub if_no_reply: Option<String>,
    /// The rest of the first `Pick:` line right under the title, such
    /// as `B`.
    pub pick: Option<String>,
    /// The rest of the second `Pick:` line, such as `A`, which is the
    /// pick before the last change. `None` for a pick nobody changed.
    pub changed_from: Option<String>,
    /// The rest of the `Held:` line, which names what waits for the user.
    pub held: Option<String>,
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

impl ItemState {
    /// Tells whether the item waits on the user. A held pick does.
    pub(crate) fn waits(&self) -> bool {
        !matches!(self, ItemState::Pick { .. })
    }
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

/// The Open Questions items of the cards in `LISTED_STAGES`, split by
/// whether they wait on the user.
pub(crate) struct ItemsByState {
    /// Questions and held picks.
    pub questions: Vec<OpenQuestion>,
    /// Picks with no `Held:` line.
    pub picks: Vec<OpenQuestion>,
}

/// Returns the Open Questions items on cards in `LISTED_STAGES`, from
/// one `card list` call. Each list is sorted as `sort_oldest_first` says.
///
/// # Errors
///
/// The `card` failure, so no caller shows a partial list as all that
/// waits.
pub(crate) fn read_open_items(cards: &dyn Cards) -> Result<ItemsByState, CardError> {
    Ok(split_open_items(&cards.list_cards()?))
}

/// Splits the Open Questions items of `listed`, as `read_open_items`
/// does, for a caller that already ran `card list`.
pub(crate) fn split_open_items(listed: &[ListedCard]) -> ItemsByState {
    let mut items = ItemsByState {
        questions: Vec::new(),
        picks: Vec::new(),
    };
    for card in listed {
        if !LISTED_STAGES.contains(&card.stage) {
            continue;
        }
        for item in &card.open_questions {
            let list = if read_item_state(&item.lines).waits() {
                &mut items.questions
            } else {
                &mut items.picks
            };
            list.push(OpenQuestion {
                key: card.key.clone(),
                project: card.project.clone(),
                number: item.number,
                title: item.text.clone(),
                lines: item.lines.clone(),
                sessions: card.sessions.clone(),
                asked_on: item.asked,
            });
        }
    }
    sort_oldest_first(&mut items.questions);
    sort_oldest_first(&mut items.picks);
    items
}

/// Returns the items of `read_open_items` that wait on the user, so a
/// pick is left out and a held pick stays.
///
/// # Errors
///
/// As `read_open_items`.
pub(crate) fn read_open_questions(cards: &dyn Cards) -> Result<Vec<OpenQuestion>, CardError> {
    Ok(read_open_items(cards)?.questions)
}

/// Sorts `items` oldest first, items asked on one day in key and number
/// order, and undated items last.
fn sort_oldest_first(items: &mut [OpenQuestion]) {
    items.sort_by_key(|item| {
        // `None` sorts before every date, so this puts undated items last.
        let undated = item.asked_on.is_none();
        (undated, item.asked_on, item.key.clone(), item.number)
    });
}

/// Returns each of the question's sessions where a person typed a
/// message on or after the day it was asked, with the newest such
/// message's time. The user may have answered there, so the hub reads
/// that pane before it asks again. `is_typed_by_user` decides which
/// messages are a person's. The item gives only the day, so a message
/// typed earlier that day counts too.
///
/// # Errors
///
/// The first read from `program` that fails.
pub(crate) fn find_typed_since_asked(
    program: &dyn Program,
    question: &OpenQuestion,
    time_zone: &TimeZone,
) -> Result<Vec<(String, Timestamp)>, ProgramError> {
    let Some(since) = question
        .asked_on
        .and_then(|date| date.to_zoned(time_zone.clone()).ok())
    else {
        return Ok(Vec::new());
    };
    let mut typed = Vec::new();
    for session in &question.sessions {
        let newest = program
            .read_user_messages_since(session, since.timestamp())?
            .into_iter()
            .filter(|message| is_typed_by_user(&message.text))
            .map(|message| message.at)
            .max();
        typed.extend(newest.map(|at| (session.clone(), at)));
    }
    Ok(typed)
}

/// Splits a question's later lines, such as `OpenQuestion::lines`,
/// into parts. A line that starts with a space carries on the line
/// above it, as `hub ask` reads a question file. A `- ` line with no
/// label, such as `- see the PR first`, stays in `text`. The `Pick:`
/// and `Held:` lines right under the title go to `pick`,
/// `changed_from` and `held`.
pub(crate) fn split_question(lines: &[String]) -> QuestionParts {
    let mut parts = QuestionParts::default();
    let body = strip_state_lines(lines);
    let state_lines = &lines[..lines.len() - body.len()];
    for line in state_lines {
        parts.add_state_line(line.trim());
    }
    let mut last = None;
    for line in body {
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

/// Reads the state from an item's lines. Only the `Pick:` and `Held:`
/// lines right under the title count, so a `Pick: A` line lower down
/// makes no pick. The first `Pick:` line gives `choice`. When it names
/// no choice's label, the item is a `Question`.
pub(crate) fn read_item_state(lines: &[String]) -> ItemState {
    let parts = split_question(lines);
    let names_choice = |label: &String| parts.choices.iter().any(|line| &line.label == label);
    match (parts.pick, parts.held) {
        (Some(choice), None) if names_choice(&choice) => ItemState::Pick { choice },
        (Some(choice), Some(held)) if names_choice(&choice) => ItemState::HeldPick { choice, held },
        _ => ItemState::Question,
    }
}

/// Returns the line shown under the title of an item with a `Held:`
/// line. A held pick gives `Went ahead on A. Waits for you:
/// data-shape.` A question that `hub ask --wait` filed has no `Pick:`
/// line and gives `Waits for you: merge.` Returns `None` for any other
/// item, such as one whose `Pick:` names no choice.
pub(crate) fn format_held_note(parts: &QuestionParts) -> Option<String> {
    let held = parts.held.as_ref()?;
    let Some(choice) = &parts.pick else {
        return Some(format!("Waits for you: {held}."));
    };
    if !parts.choices.iter().any(|line| &line.label == choice) {
        return None;
    }
    Some(format!("Went ahead on {choice}. Waits for you: {held}."))
}

/// Returns `lines` without the `Pick:` and `Held:` lines right under
/// the title.
pub(crate) fn strip_state_lines(lines: &[String]) -> &[String] {
    let head = lines
        .iter()
        .take_while(|line| is_state_line(line.trim()))
        .count();
    &lines[head..]
}

/// Tells whether `line` starts with `Pick:` or `Held:`.
pub(crate) fn is_state_line(line: &str) -> bool {
    line.starts_with(PICK) || line.starts_with(HELD)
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
    /// Records one `Pick:` or `Held:` line from right under the title.
    /// It keeps the first two `Pick:` lines and the first `Held:` line.
    /// The second `Pick:` line is the pick before the last change.
    fn add_state_line(&mut self, line: &str) {
        if let Some(rest) = line.strip_prefix(PICK) {
            let label = Some(rest.trim().to_owned());
            if self.pick.is_none() {
                self.pick = label;
            } else if self.changed_from.is_none() {
                self.changed_from = label;
            }
        } else if let Some(rest) = line.strip_prefix(HELD) {
            self.held.get_or_insert_with(|| rest.trim().to_owned());
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample question's lines, with the given `Pick:` and `Held:`
    /// lines above them.
    fn make_item_lines(head: &[&str]) -> Vec<String> {
        let question = [
            "Which name?",
            "- A. `--new`",
            "- B. `--since-last`",
            "Recommended: A.",
        ];
        head.iter()
            .chain(&question)
            .map(|line| (*line).to_owned())
            .collect()
    }

    /// A hand edit can leave a `Pick:` line that `hub` would never
    /// write. One below the choices is in the wrong place, and one that
    /// names no choice gives the work nothing to go on with. Each item
    /// still waits, or the edit would hide a question from the user.
    #[test]
    fn read_item_state_ignores_unusable_pick_lines() {
        let cases = [
            ("below-choices", &[][..], &["Pick: A"][..]),
            ("unknown-label", &["Pick: whichever is faster"][..], &[][..]),
        ];
        for (name, head, tail) in cases {
            let mut lines = make_item_lines(head);
            lines.extend(tail.iter().map(|line| (*line).to_owned()));

            assert_eq!(read_item_state(&lines), ItemState::Question, "{name}");
        }
    }
}
