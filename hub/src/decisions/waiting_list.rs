//! Does the work of `hub waiting`. It prints everything that waits on the
//! user, each wait once, and puts the list's length on the front hub's
//! sidebar row. The hub ends every message to the user with this output,
//! so a wait never hides higher up the chat. Read `run_waiting` first.
//! `hub waiting --set-count N` sets only that row, with the count and,
//! while the user is away, the word `away`. regent's board timer runs it.

use std::collections::BTreeMap;

use jiff::{Timestamp, Zoned};

use super::pick_list::format_pick_count_line;
use crate::board::queue::{Hubs, read_reading_with_cards};
use crate::decisions::question_numbers::{Batch, NumberFile, give_and_save_numbers};
use crate::decisions::questions::{
    ItemsByState, OpenQuestion, format_held_note, split_open_items, split_question,
    strip_state_lines,
};
use crate::decisions::waits::{
    SessionWait, SessionWaitKind, Wait, WaitFacts, WaitKind, list_wait_numbers, list_waits,
    read_session_waits,
};
use crate::external::cards::CardKey;
use crate::layout::sidebar::list_front_hubs;
use crate::presence::away_file::{self, TimeForm, format_away_time};
use crate::shared::Outcome;
use crate::shared::{HubError, Tools};

/// One numbered question as `format_question_block` prints it, from a
/// card or from a session wait.
struct ListedQuestion {
    number: u8,
    title: String,
    /// What follows the title in the round brackets, a card key or a
    /// session's name, with ", session gone" after a gone session's
    /// name.
    source: String,
    /// The date part of the title line, `asked 2026-12-24` or
    /// `undated`.
    asked: String,
    lines: Vec<String>,
}

/// What one run of `hub waiting` read, for either way of printing it.
struct WaitRead {
    /// The whole wait list, in list order.
    waits: Vec<Wait>,
    /// The questions that have a Q number.
    shown: Vec<ListedQuestion>,
    /// How many questions past Q9 got no number.
    held: usize,
    /// One line for each held session question.
    held_lines: Vec<String>,
    /// How many picks went ahead and are not listed.
    picks: usize,
    /// One line for each thing the list could not read.
    notes: Vec<String>,
}

/// Prints a first line that counts the waits by kind, such as
/// `5 wait on you: 1 approval, 2 questions, 2 tabs.`, or `Nothing
/// waits on you.` Each wait follows in list order, a question as its
/// `**Q3. TITLE (KEY, asked 2026-11-25)**` line and the lines under
/// it, and every other wait as the one line `format_wait_line` gives.
///
/// The number in each title line is the question number that
/// `give_and_save_numbers` gives, the same in every hub on this PC, so
/// a reply key such as `Q3A` names one question. Past Q9, a line such
/// as `Held: 1 question, shown once Q1 to Q9 are answered.` counts the
/// rest, and the first line and the sidebar count include them.
///
/// A pick is an item whose `Pick:` line names the choice its work goes
/// on with. It is not listed unless its item has a `Held:` line too,
/// which makes it a held pick. One line after the waits counts
/// the unlisted picks, such as `2 picks went ahead without you.` While
/// the user is away, a line after that says so, such as
/// `You are away since 17:51. Say "back" when you are back.`
///
/// A failed read of the cards or the session waits, or a failed
/// number write, prints one line and changes nothing, so no question
/// loses its number while the others cannot be read. A failed sidebar
/// write adds a last line, since the waits matter more than the row.
pub fn run_waiting(tools: &Tools<'_>, now: &Zoned) -> Result<Outcome, HubError> {
    let read = match read_wait_list(tools, now) {
        Ok(read) => read,
        Err(line) => return Ok(Outcome::from_line(line)),
    };
    let mut lines = vec![format_count_line(&read.waits)];
    let proposal_count = count_proposal_waits(&read.waits);
    let mut is_first_proposal = true;
    for wait in &read.waits {
        let question = wait
            .number
            .and_then(|number| read.shown.iter().find(|shown| shown.number == number));
        if let Some(question) = question {
            lines.extend(format_question_block(question));
        } else if wait.kind == WaitKind::Proposal {
            // Every proposal folds into one row, at the first one's place.
            if is_first_proposal {
                lines.push(format_proposal_row(proposal_count));
            }
            is_first_proposal = false;
        } else if let Some(line) = format_wait_line(wait, now.timestamp()) {
            lines.push(line);
        }
    }
    lines.extend(format_reply_lines(&read));
    if read.picks > 0 {
        lines.push(format_pick_count_line(read.picks));
    }
    let away_since = away_file::read_away(tools.state_folder).state.since;
    if let Some(since) = &away_since {
        lines.push(format!(
            "You are away since {}. Say \"back\" when you are back.",
            format_away_time(since, now, TimeForm::Short)
        ));
    }
    lines.extend(read.notes.iter().cloned());
    let count = read.waits.len();
    if let Err(error) = show_count_and_away_on_hub(tools, count, away_since.is_some()) {
        lines.push(format!("Sidebar count not set: {error}"));
    }
    Ok(Outcome { lines })
}

/// Runs `hub waiting --json`, which prints the same wait list as one
/// line, such as `{"waiting_count":1,"waits":[...]}`, after it gives
/// the question numbers and sets the sidebar count as `run_waiting`
/// does. A failed read prints the one plain line `run_waiting` prints.
pub fn run_waiting_json(tools: &Tools<'_>, now: &Zoned) -> Result<Outcome, HubError> {
    let read = match read_wait_list(tools, now) {
        Ok(read) => read,
        Err(line) => return Ok(Outcome::from_line(line)),
    };
    let count = read.waits.len();
    // A caller reads only the JSON line, so a failed row write is dropped.
    let _ = show_count_and_away_on_hub(tools, count, away_file::is_user_away(tools.state_folder));
    let reply = serde_json::json!({ "waiting_count": count, "waits": read.waits });
    Ok(Outcome::from_line(reply.to_string()))
}

/// Counts the waits `hub waiting` would list now, for a command that
/// sets the sidebar count and prints no list.
///
/// # Errors
///
/// The one line `run_waiting` prints when the list cannot be read.
pub(crate) fn count_waits(tools: &Tools<'_>, now: &Zoned) -> Result<usize, String> {
    Ok(read_wait_list(tools, now)?.waits.len())
}

/// Lists the cards, gives the question numbers, then runs the board
/// read on those same cards, so the wait list and its count are the
/// ones `hub board --json` gives. When the board read fails, as with
/// no Herdr, the list holds the questions and the saved session waits
/// alone and a note says why.
///
/// # Errors
///
/// The one line to print when the cards or the session waits cannot
/// be read or the numbers cannot be saved.
fn read_wait_list(tools: &Tools<'_>, now: &Zoned) -> Result<WaitRead, String> {
    let listed = tools
        .cards
        .list_cards_and_skipped()
        .map_err(|error| format!("Questions could not be read: {error}"))?;
    let ItemsByState { questions, picks } = split_open_items(&listed.cards);
    let session_waits = read_session_waits(tools.state_folder)
        .map_err(|error| format!("Session waits could not be read: {error}"))?
        .waits;
    let session_questions: Vec<SessionWait> = session_waits
        .iter()
        .filter(|record| record.kind == SessionWaitKind::Question)
        .cloned()
        .collect();
    let batch = give_and_save_numbers(
        tools.state_folder,
        NumberFile::Questions,
        &questions,
        &session_questions,
    )
    .map_err(|error| format!("Question numbers could not be saved: {error}"))?;
    // The numbers are saved first, so the board read finds them in their file.
    let hubs = Hubs::Live(tools.runs_folder.to_owned());
    let board_waits = match read_reading_with_cards(tools, &hubs, now.time_zone(), Some(Ok(listed)))
    {
        Ok(reading) => match reading
            .problems
            .iter()
            .find(|line| line.starts_with("waits: "))
        {
            Some(problem) => Err(problem.clone()),
            None => Ok(reading.waits),
        },
        Err(error) => Err(format!("Sessions could not be read: {error}")),
    };
    let mut notes = Vec::new();
    let waits = board_waits.unwrap_or_else(|note| {
        notes.push(note);
        list_saved_waits(&questions, &session_waits, &batch, now.timestamp())
    });
    let mut shown: Vec<ListedQuestion> = questions
        .iter()
        .filter_map(|question| {
            let number = batch.find_card_question(question)?.number;
            Some(make_listed_card_question(number, question))
        })
        .collect();
    let mut held_lines = Vec::new();
    for record in &session_questions {
        match batch.find_session_question(record) {
            Some(entry) => {
                let is_gone = waits.iter().any(|wait| {
                    let is_this_record = wait.id == record.id;
                    is_this_record && wait.names_gone_session()
                });
                shown.push(make_listed_session_question(
                    entry.number,
                    record,
                    is_gone,
                    now,
                ));
            }
            None => held_lines.push(format!(
                "- {} ({}) {}",
                record.id, record.session, record.text
            )),
        }
    }
    let held = questions.len() + session_questions.len() - shown.len();
    Ok(WaitRead {
        waits,
        shown,
        held,
        held_lines,
        picks: picks.len(),
        notes,
    })
}

/// Returns the wait list of the questions and the saved session waits
/// alone, for a run whose board read failed. A session shows as gone
/// only where the last `sync_marks` pass saved it so.
fn list_saved_waits(
    questions: &[OpenQuestion],
    session_waits: &[SessionWait],
    batch: &Batch,
    now: Timestamp,
) -> Vec<Wait> {
    let numbers = list_wait_numbers(batch, questions, session_waits);
    list_waits(&WaitFacts {
        cards: &[],
        questions,
        approvals: &[],
        proposals: &[],
        session_waits,
        agents: &[],
        faults: &[],
        pane_lines: &BTreeMap::new(),
        numbers: &numbers,
        now,
    })
}

/// Runs `hub waiting --set-count N`, which only labels the front hub's
/// sidebar row, with `count` and, while the user is away, the word
/// `away`. regent runs it after each board read, with
/// the count that read gave, so the row follows the wait list even when
/// the hub agent skips `hub waiting`. It reads no card and gives no
/// question numbers, since a timer must not renumber questions.
///
/// Prints nothing on success, and one line when the sidebar write fails.
pub fn run_set_count(tools: &Tools<'_>, count: usize) -> Result<Outcome, HubError> {
    let user_is_away = away_file::is_user_away(tools.state_folder);
    let lines = match show_count_and_away_on_hub(tools, count, user_is_away) {
        Ok(()) => Vec::new(),
        Err(error) => vec![format!("Sidebar count not set: {error}")],
    };
    Ok(Outcome { lines })
}

/// Returns the card question `question` as Q`number`.
fn make_listed_card_question(number: u8, question: &OpenQuestion) -> ListedQuestion {
    let asked = match question.asked_on {
        Some(date) => format!("asked {date}"),
        None => "undated".to_owned(),
    };
    ListedQuestion {
        number,
        title: question.title.clone(),
        source: question.key.as_str().to_owned(),
        asked,
        lines: format_item_lines(question),
    }
}

/// Returns the session question `wait` as Q`number`, dated in the
/// time zone of `now`. When `is_gone` is set, `, session gone`
/// follows the session's name.
fn make_listed_session_question(
    number: u8,
    wait: &SessionWait,
    is_gone: bool,
    now: &Zoned,
) -> ListedQuestion {
    let asked_on = wait.asked_at.to_zoned(now.time_zone().clone()).date();
    let source = if is_gone {
        format!("{}, session gone", wait.session)
    } else {
        wait.session.clone()
    };
    ListedQuestion {
        number,
        title: wait.text.clone(),
        source,
        asked: format!("asked {asked_on}"),
        lines: wait.list_question_lines(),
    }
}

/// Returns the first line, which counts `waits` by kind in list
/// order, such as `3 wait on you: 1 approval, 2 questions.` A session
/// question counts as a question.
fn format_count_line(waits: &[Wait]) -> String {
    if waits.is_empty() {
        return "Nothing waits on you.".to_owned();
    }
    let words = [
        (WaitKind::Fault, "fault"),
        (WaitKind::Approval, "approval"),
        (WaitKind::Question, "question"),
        (WaitKind::Tab, "tab"),
        (WaitKind::Proposal, "proposal"),
        (WaitKind::Card, "card"),
        (WaitKind::Review, "review"),
    ];
    let count_kind = |kind: WaitKind| {
        waits
            .iter()
            .filter(|wait| match wait.kind {
                WaitKind::SessionQuestion => kind == WaitKind::Question,
                other => other == kind,
            })
            .count()
    };
    let parts: Vec<String> = words
        .iter()
        .filter_map(|(kind, word)| match count_kind(*kind) {
            0 => None,
            1 => Some(format!("1 {word}")),
            count => Some(format!("{count} {word}s")),
        })
        .collect();
    format!("{} wait on you: {}.", waits.len(), parts.join(", "))
}

/// Returns an empty line, the title line and the later lines of one
/// numbered question.
fn format_question_block(question: &ListedQuestion) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        format!(
            "**Q{}. {} ({}, {})**",
            question.number, question.title, question.source, question.asked
        ),
    ];
    lines.extend(question.lines.iter().cloned());
    lines
}

/// Returns the lines that close the questions of `read`, which are an
/// empty line, the `Held:` lines when a question got no number, and
/// `Reply like`. It returns no line when no question has a number.
fn format_reply_lines(read: &WaitRead) -> Vec<String> {
    let Some(first) = read.shown.iter().map(|question| question.number).min() else {
        return Vec::new();
    };
    let mut lines = vec![String::new()];
    let held = read.held;
    if held > 0 {
        let plural = if held == 1 { "" } else { "s" };
        lines.push(format!(
            "Held: {held} question{plural}, shown once Q1 to Q9 are answered."
        ));
        lines.extend(read.held_lines.iter().cloned());
    }
    lines.push(format!("Reply like `Q{first}A`."));
    lines
}

/// Returns how many waits of `waits` are proposals.
fn count_proposal_waits(waits: &[Wait]) -> usize {
    waits
        .iter()
        .filter(|wait| wait.kind == WaitKind::Proposal)
        .count()
}

/// Returns the one row that stands for every waiting proposal, such
/// as `ref 2 proposals /qg`, so five proposals take one line of a phone.
fn format_proposal_row(count: usize) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("ref {count} proposal{plural} /qg")
}

/// Returns the one line of a wait that is no question, such as
/// `tab docs-fix: needs the API key (go docs-fix, 3h)`, or `None` for
/// a question, which prints as a block or under `Held:`, and for a
/// proposal, which `format_proposal_row` prints. A wait asked
/// more than a day ago starts with `! `, and a gone session's line
/// ends at its text, with no command and no age.
fn format_wait_line(wait: &Wait, now: Timestamp) -> Option<String> {
    let session = wait.session.as_deref().unwrap_or_default();
    let key = wait.card.as_ref().map_or("", CardKey::as_str);
    let text = &wait.text;
    let answer = &wait.answer_with;
    let age = format_age_note(wait, now);
    let line = match wait.kind {
        WaitKind::Question | WaitKind::SessionQuestion | WaitKind::Proposal => return None,
        WaitKind::Fault => format!("!   {text} ({answer})"),
        WaitKind::Approval => {
            let reference = wait.id.trim_start_matches("apv:");
            format!("apv {reference} {text} {answer}")
        }
        WaitKind::Tab if wait.names_gone_session() => format!("tab {session}: {text}"),
        WaitKind::Tab => format!("tab {session}: {text} ({answer}{age})"),
        WaitKind::Card => format!("card {key}: {text} ({answer}{age})"),
        WaitKind::Review => format!("rev {key} {text}"),
    };
    if wait.is_old(now) {
        Some(format!("! {line}"))
    } else {
        Some(line)
    }
}

/// Returns how long ago `wait` was asked as it follows the answer in
/// the brackets, such as `, 3h`, `, 40m` or `, 2d`. A wait that keeps
/// no time gives an empty string.
fn format_age_note(wait: &Wait, now: Timestamp) -> String {
    let Some(asked) = wait.asked_at else {
        return String::new();
    };
    let age = now.duration_since(asked);
    match age.as_hours() {
        hours @ 24.. => format!(", {}d", hours / 24),
        hours @ 1.. => format!(", {hours}h"),
        _ => format!(", {}m", age.as_mins().max(0)),
    }
}

/// Returns the lines printed under a question's title. A held pick's
/// `Pick:` and `Held:` lines print as one line, and so does the
/// `Held:` line of a question asked with `hub ask --wait`.
fn format_item_lines(question: &OpenQuestion) -> Vec<String> {
    let Some(note) = format_held_note(&split_question(&question.lines)) else {
        return question.lines.clone();
    };
    let mut lines = vec![note];
    lines.extend(strip_state_lines(&question.lines).iter().cloned());
    lines
}

/// Puts the count `waiting`, and the word `away` when `away` is set, on
/// the sidebar row of the first front hub, the hub the "go to" list
/// shows first. It does nothing when this machine runs no hub.
pub(crate) fn show_count_and_away_on_hub(
    tools: &Tools<'_>,
    waiting: usize,
    away: bool,
) -> Result<(), HubError> {
    let agents = tools.herdr.list_agent_panes()?;
    if let Some(hub) = list_front_hubs(tools.runs_folder, &agents)?.first() {
        tools
            .herdr
            .show_waiting_count(&hub.pane_id, waiting, away)?;
    }
    Ok(())
}
