//! Runs `hub waiting`, which prints each question that waits on the
//! user, on a card or as a session question. Then it prints each flag
//! wait with its reason, and names each other session that waits in
//! its tab. It puts the question count on the front hub's sidebar
//! row, with the word `away` while the user is away. The hub ends
//! every message to the user with this output, so a question never
//! hides higher up the chat.
//! `hub waiting --set-count N` sets only that row, with the count and,
//! while the user is away, the word `away`. regent's board timer runs it.

use jiff::Zoned;

use super::Outcome;
use super::picks::format_pick_count_line;
use super::sidebar::list_front_hubs;
use crate::external::herdr::Agent;
use crate::shared::away::{self, TimeForm, format_away_time};
use crate::shared::question_numbers::{NumberFile, give_and_save_numbers};
use crate::shared::questions::{
    OpenQuestion, format_held_note, read_open_items, split_question, strip_state_lines,
};
use crate::shared::waits::{SessionWait, SessionWaitKind, read_session_waits};
use crate::shared::{HubError, Tools, lifecycle};

/// One numbered question as `format_questions` prints it, from a card
/// or from a session wait.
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

/// Prints `N questions wait on you.`, then each open question as a
/// `**Q3. TITLE (KEY, asked 2026-11-25)**` line and its later lines, then
/// a `Reply like` line, or `No question waits on you.` when none waits.
/// The number in each title line is the question number that
/// `give_and_save_numbers` gives, the same in every hub on this PC, so
/// a reply key such as `Q3A` names one question. Past Q9, a line such
/// as `Held: 1 question, shown once Q1 to Q9 are answered.` counts the
/// rest, and N and the sidebar count include them.
///
/// A session question is numbered after the card questions, and its
/// title line names its session in place of a card key.
///
/// A pick is an item whose `Pick:` line names the choice its work goes
/// on with. It is not listed unless its item has a `Held:` line too,
/// which makes it a held pick. One line after the questions counts
/// the unlisted picks, such as `2 picks went ahead without you.` While
/// the user is away, a line after that says so, such as
/// `You are away since 17:51. Say "back" when you are back.`
///
/// Each flag wait comes next, as `format_flag_wait_lines` says, then
/// the lines `format_tab_wait_lines` gives. The numbers and the
/// sidebar count cover questions only. The session waits come from
/// their file, so they print in any session and when Herdr fails.
///
/// A failed read of the cards or the session waits, or a failed
/// number write, prints one line and changes nothing, so no question
/// loses its number while the others cannot be read. A failed sidebar
/// write adds a last line, since the questions matter more than the row.
pub fn run_waiting(tools: &Tools<'_>, now: &Zoned) -> Result<Outcome, HubError> {
    let (questions, picks) = match read_open_items(tools.cards) {
        Ok(items) => (items.questions, items.picks),
        Err(error) => {
            return Ok(Outcome::from_line(format!(
                "Questions could not be read: {error}"
            )));
        }
    };
    let session_waits = match read_session_waits(tools.state_folder) {
        Ok(file) => file.waits,
        Err(error) => {
            return Ok(Outcome::from_line(format!(
                "Session waits could not be read: {error}"
            )));
        }
    };
    let (session_questions, flags): (Vec<SessionWait>, Vec<SessionWait>) = session_waits
        .into_iter()
        .partition(|wait| wait.kind == SessionWaitKind::Question);
    let batch = match give_and_save_numbers(
        tools.state_folder,
        NumberFile::Questions,
        &questions,
        &session_questions,
    ) {
        Ok(batch) => batch,
        Err(error) => {
            return Ok(Outcome::from_line(format!(
                "Question numbers could not be saved: {error}"
            )));
        }
    };
    // One Herdr read serves the gone check and the tab lines.
    let agents = tools.herdr.list_agents().map_err(HubError::from);
    let listed_agents = agents.as_deref().ok();
    let mut shown: Vec<ListedQuestion> = questions
        .iter()
        .filter_map(|question| {
            let number = batch.find_card_question(question)?.number;
            Some(make_listed_card_question(number, question))
        })
        .collect();
    let mut held_lines = Vec::new();
    for wait in &session_questions {
        match batch.find_session_question(wait) {
            Some(entry) => {
                let is_gone = is_session_gone(tools, listed_agents, &wait.session);
                shown.push(make_listed_session_question(
                    entry.number,
                    wait,
                    is_gone,
                    now,
                ));
            }
            None => held_lines.push(format!("- {} ({}) {}", wait.id, wait.session, wait.text)),
        }
    }
    shown.sort_by_key(|question| question.number);
    let open_count = questions.len() + session_questions.len();
    let mut lines = format_questions(&shown, open_count - shown.len(), &held_lines);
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
    lines.extend(format_flag_wait_lines(tools, &flags, listed_agents));
    match &agents {
        Ok(agents) => lines.extend(format_tab_wait_lines(tools, agents, &flags)),
        Err(error) => lines.push(format!("Sessions could not be read: {error}")),
    }
    if let Err(error) = show_count_and_away_on_hub(tools, open_count, away_since.is_some()) {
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

/// Returns whether the session of a wait is gone, which means the
/// Herdr reply in `agents` lists no session of that name and none is
/// parked under it. With no reply, no session counts as gone, and
/// neither does a session whose parked record cannot be opened.
fn is_session_gone(tools: &Tools<'_>, agents: Option<&[Agent]>, session: &str) -> bool {
    let Some(agents) = agents else {
        return false;
    };
    let is_listed = agents.iter().any(|agent| agent.name == session);
    let is_known_unparked = matches!(tools.parked.find_parked_record(session), Ok(None));
    !is_listed && is_known_unparked
}

/// Returns the lines `run_waiting` prints for the numbered questions
/// in `shown` and `held` more. `held_session_lines` name the held
/// session questions, one line each, under the `Held:` line.
fn format_questions(
    shown: &[ListedQuestion],
    held: usize,
    held_session_lines: &[String],
) -> Vec<String> {
    let Some(first) = shown.first() else {
        return vec!["No question waits on you.".to_owned()];
    };
    let count = match shown.len() + held {
        1 => "1 question waits".to_owned(),
        count => format!("{count} questions wait"),
    };
    let mut lines = vec![format!("{count} on you.")];
    for question in shown {
        lines.push(String::new());
        lines.push(format!(
            "**Q{}. {} ({}, {})**",
            question.number, question.title, question.source, question.asked
        ));
        lines.extend(question.lines.iter().cloned());
    }
    lines.push(String::new());
    if held > 0 {
        let plural = if held == 1 { "" } else { "s" };
        lines.push(format!(
            "Held: {held} question{plural}, shown once Q1 to Q9 are answered."
        ));
        lines.extend(held_session_lines.iter().cloned());
    }
    lines.push(format!("Reply like `Q{}A`.", first.number));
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

/// Returns one line for each flag wait in `flags`, oldest first, such
/// as `tab docs-fix: needs the API key (go docs-fix)`. A gone
/// session's line ends `(session gone)`, since it has no tab to go to.
fn format_flag_wait_lines(
    tools: &Tools<'_>,
    flags: &[SessionWait],
    agents: Option<&[Agent]>,
) -> Vec<String> {
    let mut flags: Vec<&SessionWait> = flags.iter().collect();
    flags.sort_by_key(|wait| wait.asked_at);
    flags
        .iter()
        .map(|wait| {
            let session = &wait.session;
            let action = if is_session_gone(tools, agents, session) {
                "session gone".to_owned()
            } else {
                format!("go {session}")
            };
            format!("tab {session}: {} ({action})", wait.text)
        })
        .collect()
}

/// Returns the lines that name each session of `agents` waiting in
/// its tab, by name, such as an empty line, `1 session waits in its
/// tab:` and `- build-fix: blocked`, or no line when none waits. It
/// reads no card or report, since the hub runs this before every
/// message. This hub's own pane is left out, as on the board, and so
/// is a session with a flag wait in `flags`, which has its own line.
fn format_tab_wait_lines(
    tools: &Tools<'_>,
    agents: &[Agent],
    flags: &[SessionWait],
) -> Vec<String> {
    let has_flag_wait = |agent: &Agent| flags.iter().any(|wait| wait.session == agent.name);
    let mut waits: Vec<(&str, &str)> = agents
        .iter()
        .filter(|agent| Some(agent.pane_id.as_str()) != tools.own_pane)
        .filter(|agent| !has_flag_wait(agent))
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
