//! Runs `hub waiting`, which prints each question that waits on the
//! user, then names each session that waits in its tab, and puts the
//! question count on the front hub's sidebar row, with the word `away`
//! while the user is away. The hub ends every message to the user with
//! this output, so a question never hides higher up the chat.
//! `hub waiting --set-count N` sets only that row, with the count and,
//! while the user is away, the word `away`. regent's board timer runs it.

use jiff::Zoned;

use super::Outcome;
use super::picks::format_pick_count_line;
use super::sidebar::list_front_hubs;
use crate::shared::away::{self, TimeForm, format_away_time};
use crate::shared::question_numbers::{NumberFile, give_and_save_numbers};
use crate::shared::questions::{
    OpenQuestion, format_held_note, read_open_items, split_question, strip_state_lines,
};
use crate::shared::{HubError, Tools, lifecycle};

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
/// the unlisted picks, such as `2 picks went ahead without you.` While
/// the user is away, a line after that says so, such as
/// `You are away since 17:51. Say "back" when you are back.`
///
/// The lines `read_tab_wait_lines` gives come after all of these, and
/// the numbers and the sidebar count cover questions only.
///
/// A failed card read or number write prints one line and changes
/// nothing. A failed sidebar write adds a last line, since the
/// questions matter more than the row.
pub fn run_waiting(tools: &Tools<'_>, now: &Zoned) -> Result<Outcome, HubError> {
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
    let away_since = away::read_away(tools.state_folder).state.since;
    if let Some(since) = &away_since {
        lines.push(format!(
            "You are away since {}. Say \"back\" when you are back.",
            format_away_time(since, now, TimeForm::Short)
        ));
    }
    lines.extend(read_tab_wait_lines(tools));
    if let Err(error) = show_count_and_away_on_hub(tools, questions.len(), away_since.is_some()) {
        lines.push(format!("Sidebar count not set: {error}"));
    }
    Ok(Outcome { lines })
}

/// Runs `hub waiting --set-count N`, which only labels the front hub's
/// sidebar row, with `count` and, while the user is away, the word
/// `away`. regent runs it after each board read, with
/// the count that read gave, so the row follows the questions even when
/// the hub agent skips `hub waiting`. It reads no card and gives no
/// question numbers, since a timer must not renumber questions.
///
/// Prints nothing on success, and one line when the sidebar write fails.
pub fn run_set_count(tools: &Tools<'_>, count: usize) -> Result<Outcome, HubError> {
    let user_is_away = away::is_user_away(tools.state_folder);
    let lines = match show_count_and_away_on_hub(tools, count, user_is_away) {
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

/// Returns the lines that name each session waiting in its tab, by
/// name, such as an empty line, `1 session waits in its tab:` and
/// `- build-fix: blocked`, or no line when none waits. It asks Herdr
/// once and reads no card or report, since the hub runs this before
/// every message. This hub's own pane is left out, as on the board. A
/// failed read gives one line, so the questions still print.
fn read_tab_wait_lines(tools: &Tools<'_>) -> Vec<String> {
    let agents = match tools.herdr.list_agents() {
        Ok(agents) => agents,
        Err(error) => {
            let error = HubError::from(error);
            return vec![format!("Sessions could not be read: {error}")];
        }
    };
    let mut waits: Vec<(&str, &str)> = agents
        .iter()
        .filter(|agent| Some(agent.pane_id.as_str()) != tools.own_pane)
        .filter_map(|agent| Some((agent.name.as_str(), lifecycle::find_tab_wait(agent)?)))
        .collect();
    waits.sort_unstable();
    let heading = match waits.len() {
        0 => return Vec::new(),
        1 => "1 session waits in its tab:".to_owned(),
        count => format!("{count} sessions wait in their tabs:"),
    };
    let mut lines = vec![String::new(), heading];
    lines.extend(waits.iter().map(|(name, why)| format!("- {name}: {why}")));
    lines
}

/// Puts the count `waiting`, and the word `away` when `away` is set, on
/// the sidebar row of the first front hub, the hub the "go to" list
/// shows first. It does nothing when this machine runs no hub.
pub(super) fn show_count_and_away_on_hub(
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
