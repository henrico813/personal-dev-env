//! Does the work of `hub flag` and `hub unflag`, which save and end a
//! session's flag wait. `sync_marks` then sets or clears a worker's
//! "needs you" mark, and the commands set a hub's row themselves.

use std::path::Path;

use jiff::Zoned;

use crate::decisions::waits::{
    SessionWait, SessionWaitKind, WaitEnd, choose_marked_states, close_session_wait, is_row_synced,
    save_session_wait, sync_marks_or_warn,
};
use crate::external::herdr::Agent;
use crate::layout::sidebar;
use crate::sessions::facts;
use crate::shared::Outcome;
use crate::shared::{AgentName, HubError, Tools};

/// Saves the session's flag wait with the reason `why`, then shows
/// "needs you" on its sidebar row. With no `name` it flags the session
/// that runs the command, and without `on_this_machine` it sets the
/// mark and saves no wait. With `on_this_machine`, it then sets the
/// "go to" list again.
///
/// # Errors
///
/// `HubError::NotDone`, saving and marking nothing, when `why` is
/// blank or has a line break, or `name` is missing without
/// `on_this_machine`. Herdr's error, saving and marking nothing, when
/// it cannot find the session, as for a name it does not list.
/// `HubError::File` as `save_session_wait`.
/// `HubError::PartlyDone` when the wait was saved and the mark of a
/// hub's row was not set. A failed sync of a worker's mark is no
/// error, and prints a last line that starts `Marks not synced`.
pub fn run_flag(
    tools: &Tools<'_>,
    name: Option<&AgentName>,
    why: &str,
    on_this_machine: bool,
    run: Option<&Path>,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let why = read_why(why, "flag")?;
    let agent = match name {
        Some(name) => tools.herdr.get_agent(name.as_str())?,
        None if on_this_machine => facts::find_own_agent(tools, tools.own_session)?,
        None => {
            return Err(HubError::NotDone(
                "hub flag --machine needs a session name".to_owned(),
            ));
        }
    };
    let mut outcome = Outcome::from_line(format!("flagged {}", agent.name));
    let saved_id = if on_this_machine {
        let wait = SessionWait {
            id: String::new(),
            kind: SessionWaitKind::Flag,
            session: agent.name.clone(),
            pane_id: agent.pane_id.clone(),
            text: why.to_owned(),
            question: None,
            asked_at: now.timestamp(),
            by: facts::find_own_name(tools),
            run: run.map(Path::to_path_buf),
            gone: false,
        };
        Some(save_session_wait(tools.state_folder, wait)?)
    } else {
        outcome
            .lines
            .push("no wait saved, since the session is on another machine".to_owned());
        None
    };
    // The wait is saved first, so a failed mark never loses its text.
    let marked = show_mark_or_sync(tools, &agent, on_this_machine, now);
    let warning = match (marked, saved_id) {
        (Ok(warning), _) => warning,
        (Err(error), Some(id)) => {
            return Err(HubError::PartlyDone {
                done: format!("saved the wait {id}"),
                error: Box::new(error),
            });
        }
        (Err(error), None) => return Err(error),
    };
    outcome
        .lines
        .extend(refresh_go_to_list(tools, on_this_machine));
    outcome.lines.extend(warning);
    Ok(outcome)
}

/// Ends the session's flag wait with the reason `why`, which the wait
/// log keeps, then removes the "needs you" mark. It ends no question,
/// and it still ends the wait of a session that is gone, which has no
/// mark to clear. With `on_this_machine`, it then sets the "go to"
/// list again.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when `why` is blank or has
/// a line break. `HubError::File` as `close_session_wait`. Herdr's
/// error when no flag wait was ended and Herdr fails, as for a session
/// with no wait and no pane. `HubError::PartlyDone` when the wait was
/// ended and Herdr failed for any reason but a missing session. A
/// failed sync of a worker's mark is no error, as in `run_flag`.
pub fn run_unflag(
    tools: &Tools<'_>,
    name: &AgentName,
    why: &str,
    on_this_machine: bool,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let why = read_why(why, "unflag")?;
    let id = format!("flag:{}", name.as_str());
    let ended = if on_this_machine {
        let end = WaitEnd::Unflagged(why.to_owned());
        let by = facts::find_own_name(tools);
        close_session_wait(tools.state_folder, &id, end, &by, now.timestamp())?
    } else {
        None
    };
    let mut outcome = Outcome::from_line(format!("unflagged {}", name.as_str()));
    let cleared = clear_mark_and_sync(tools, name, on_this_machine, now);
    let warning = match (cleared, ended) {
        // A mark set before waits were saved has no record to end.
        (Ok(warning), _) => warning,
        (Err(error), Some(_)) if facts::is_missing_session(&error) => {
            outcome
                .lines
                .push(format!("{} is gone, so no mark was cleared", name.as_str()));
            return Ok(outcome);
        }
        (Err(error), Some(_)) => {
            return Err(HubError::PartlyDone {
                done: format!("ended the wait {id}"),
                error: Box::new(error),
            });
        }
        (Err(error), None) => return Err(error),
    };
    outcome
        .lines
        .extend(refresh_go_to_list(tools, on_this_machine));
    outcome.lines.extend(warning);
    Ok(outcome)
}

/// Returns `why` without the spaces around it. `command` is `flag` or
/// `unflag`, which the refusal names, as in `flag needs --why`.
fn read_why<'a>(why: &'a str, command: &str) -> Result<&'a str, HubError> {
    let why = why.trim();
    if why.is_empty() {
        return Err(HubError::NotDone(format!("{command} needs --why")));
    }
    // `hub waiting` prints a flag's reason on one line, and an
    // unflag's reason takes the same form.
    if why.contains(['\n', '\r']) {
        return Err(HubError::NotDone("--why must be one line".to_owned()));
    }
    Ok(why)
}

/// Shows the mark of the flag just set, through `sync_marks` for a
/// worker on this PC, whose warning line it returns when the sync
/// fails. A hub's row and a session on another machine get the mark
/// here, since `sync_marks` changes neither.
fn show_mark_or_sync(
    tools: &Tools<'_>,
    agent: &Agent,
    on_this_machine: bool,
    now: &Zoned,
) -> Result<Option<String>, HubError> {
    let is_synced = on_this_machine && is_row_synced(tools, agent)?;
    if is_synced {
        return Ok(sync_marks_or_warn(tools, now.timestamp()));
    }
    show_needs_you(tools, agent, on_this_machine)?;
    Ok(None)
}

/// Removes the marks of the session `name`, then runs `sync_marks`
/// for a worker on this PC, which marks it again when it is blocked
/// or has another saved wait. The clear comes first, so the first pass
/// of `sync_marks` saves no wait for a mark the user just removed.
fn clear_mark_and_sync(
    tools: &Tools<'_>,
    name: &AgentName,
    on_this_machine: bool,
    now: &Zoned,
) -> Result<Option<String>, HubError> {
    let agent = tools.herdr.get_agent(name.as_str())?;
    let away = shows_away_word(tools, &agent.pane_id, on_this_machine)?;
    tools.herdr.clear_marks(&agent.pane_id, away)?;
    let is_synced = on_this_machine && is_row_synced(tools, &agent)?;
    if is_synced {
        return Ok(sync_marks_or_warn(tools, now.timestamp()));
    }
    Ok(None)
}

/// Shows "needs you" on the agent's pane, in the states
/// `choose_marked_states` gives.
fn show_needs_you(tools: &Tools<'_>, agent: &Agent, on_this_machine: bool) -> Result<(), HubError> {
    let away = shows_away_word(tools, &agent.pane_id, on_this_machine)?;
    tools
        .herdr
        .mark_needs_you(&agent.pane_id, choose_marked_states(agent.status), away)?;
    Ok(())
}

/// Returns whether `pane_id` is the row that shows the word `away`,
/// so the mark keeps the word. When `on_this_machine` is false it
/// returns false, since another machine's away state is out of reach.
fn shows_away_word(
    tools: &Tools<'_>,
    pane_id: &str,
    on_this_machine: bool,
) -> Result<bool, HubError> {
    if !on_this_machine {
        return Ok(false);
    }
    let away_pane = sidebar::find_away_pane(tools)?;
    Ok(away_pane.as_deref() == Some(pane_id))
}

/// Sets the "go to" list again, so the mark's change shows even when
/// Herdr lost the filter and no `hub watch` runs. Returns a warning
/// line when that fails, since the mark is already set. With
/// `--machine` it does nothing, since that machine's run folders, which
/// name its front hub, are out of reach.
fn refresh_go_to_list(tools: &Tools<'_>, on_this_machine: bool) -> Option<String> {
    if !on_this_machine {
        return None;
    }
    let error = sidebar::sync_go_to_list(tools).err()?;
    Some(format!("could not set the go to list: {error}"))
}
