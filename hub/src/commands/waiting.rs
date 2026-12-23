//! Runs `hub waiting`, which prints each question that waits on the
//! user and puts their count on the front hub's sidebar row. The hub
//! ends every message to the user with this output, so a question
//! never hides higher up the chat. `hub waiting --set-count N` only
//! sets that count, for regent's board timer.

use super::Outcome;
use super::picks::format_pick_count_line;
use super::sidebar::list_front_hubs;
use crate::shared::question_numbers::{NumberFile, give_and_save_numbers};
use crate::shared::questions::{
    OpenQuestion, format_held_note, read_open_items, split_question, strip_state_lines,
};
use crate::shared::{HubError, Tools};

/// Prints `N questions wait on you.`, then each open question as a
/// `**Q3. TITLE (KEY, asked 2026-11-25)**` line and its later lines, then
/// a `Reply like` line, or `No question waits on you.` when none waits.
/// The number in each title line is the question number that
/// `give_and_save_numbers` gives, the same in every hub on this PC, so
/// a reply key such as `Q3A` names one question. Past Q9, a line such
/// as `Held: 1 question, shown once Q1 to Q9 are answered.` counts the
/// rest, and N and the sidebar count include them.
///
/// A pick is an item whose `Pick:` line names the choice its work goes
/// on with. It is not listed unless its item has a `Held:` line too,
/// which makes it a held pick. One line after the questions counts
/// the unlisted picks, such as `2 picks went ahead without you.`
///
/// A failed card read or number write prints one line and changes
/// nothing. A failed sidebar write adds a last line, since the
/// questions matter more than the count.
pub fn run_waiting(tools: &Tools<'_>) -> Result<Outcome, HubError> {
    let (questions, picks) = match read_open_items(tools.cards) {
        Ok(items) => (items.questions, items.picks),
        Err(error) => {
            return Ok(Outcome::from_line(format!(
                "Questions could not be read: {error}"
            )));
        }
    };
    let batch = match give_and_save_numbers(tools.state_folder, NumberFile::Questions, &questions) {
        Ok(batch) => batch,
        Err(error) => {
            return Ok(Outcome::from_line(format!(
                "Question numbers could not be saved: {error}"
            )));
        }
    };
    let mut shown: Vec<(u8, &OpenQuestion)> = questions
        .iter()
        .filter_map(|question| Some((batch.find_question(question)?.number, question)))
        .collect();
    shown.sort_by_key(|(number, _)| *number);
    let held = questions.len() - shown.len();
    let mut lines = format_questions(&shown, held);
    if !picks.is_empty() {
        lines.push(format_pick_count_line(picks.len()));
    }
    if let Err(error) = show_count_on_front_hub(tools, questions.len()) {
        lines.push(format!("Sidebar count not set: {error}"));
    }
    Ok(Outcome { lines })
}

/// Runs `hub waiting --set-count N`, which only puts `count` on the
/// front hub's sidebar row. regent runs it after each board read, with
/// the count that read gave, so the row follows the questions even when
/// the hub agent skips `hub waiting`. It reads no card and gives no
/// question numbers, since a timer must not renumber questions.
///
/// Prints nothing on success, and one line when the sidebar write fails.
pub fn run_set_count(tools: &Tools<'_>, count: usize) -> Result<Outcome, HubError> {
    let lines = match show_count_on_front_hub(tools, count) {
        Ok(()) => Vec::new(),
        Err(error) => vec![format!("Sidebar count not set: {error}")],
    };
    Ok(Outcome { lines })
}

/// Returns the lines `run_waiting` prints for the numbered questions
/// in `shown` and `held` more.
fn format_questions(shown: &[(u8, &OpenQuestion)], held: usize) -> Vec<String> {
    let Some((first, _)) = shown.first() else {
        return vec!["No question waits on you.".to_owned()];
    };
    let count = match shown.len() + held {
        1 => "1 question waits".to_owned(),
        count => format!("{count} questions wait"),
    };
    let mut lines = vec![format!("{count} on you.")];
    for (number, question) in shown {
        let asked = match question.asked_on {
            Some(date) => format!("asked {date}"),
            None => "undated".to_owned(),
        };
        lines.push(String::new());
        lines.push(format!(
            "**Q{number}. {} ({}, {asked})**",
            question.title,
            question.key.as_str()
        ));
        lines.extend(format_item_lines(question));
    }
    lines.push(String::new());
    if held > 0 {
        let plural = if held == 1 { "" } else { "s" };
        lines.push(format!(
            "Held: {held} question{plural}, shown once Q1 to Q9 are answered."
        ));
    }
    lines.push(format!("Reply like `Q{first}A`."));
    lines
}

/// Returns the lines printed under a question's title. A held pick's
/// `Pick:` and `Held:` lines print as one line.
fn format_item_lines(question: &OpenQuestion) -> Vec<String> {
    let Some(note) = format_held_note(&split_question(&question.lines)) else {
        return question.lines.clone();
    };
    let mut lines = vec![note];
    lines.extend(strip_state_lines(&question.lines).iter().cloned());
    lines
}

/// Puts `count` on the first front hub's sidebar row, the hub the "go
/// to" list shows first. Does nothing when this machine runs no hub.
fn show_count_on_front_hub(tools: &Tools<'_>, count: usize) -> Result<(), HubError> {
    let agents = tools.herdr.list_agent_panes()?;
    if let Some(hub) = list_front_hubs(tools.runs_folder, &agents)?.first() {
        tools.herdr.show_waiting_count(&hub.pane_id, count)?;
    }
    Ok(())
}
