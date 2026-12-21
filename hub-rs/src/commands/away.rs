//! Runs `hub away` and `hub back`, which save whether the user is
//! away and show it on the first front hub's sidebar row. A hub runs
//! them only on the user's word.

use jiff::Zoned;

use super::waiting::show_state_on_front_hub;
use super::{Outcome, picks};
use crate::shared::away::{self, AwayStart, TimeForm, format_away_time};
use crate::shared::questions::read_open_questions;
use crate::shared::{HubError, Tools, facts};

/// Saves that the user is away since `now` and prints
/// `Away since 17:51.`, or keeps the saved time and prints
/// `Already away since 17:51.` It adds a line when it replaced an
/// unreadable `away.json`, and a last line when the sidebar write fails.
///
/// # Errors
///
/// `HubError::File` when `away.json` cannot be written, with the
/// state unchanged.
pub fn run_away(tools: &Tools<'_>, now: &Zoned) -> Result<Outcome, HubError> {
    // A hub outside Herdr still goes away, with no name saved.
    let set_by = facts::find_own_agent(tools, tools.own_session)
        .ok()
        .map(|agent| agent.name);
    let mut lines = match away::start_away(tools.state_folder, set_by.as_deref(), now)? {
        AwayStart::Started {
            since,
            replaced_unreadable,
        } => {
            let mut lines = vec![format!(
                "Away since {}.",
                format_away_time(&since, now, TimeForm::Short)
            )];
            if replaced_unreadable {
                lines.push(
                    "away.json could not be read and was replaced; its earlier periods are lost."
                        .to_owned(),
                );
            }
            lines
        }
        AwayStart::AlreadyAway { since } => vec![format!(
            "Already away since {}.",
            format_away_time(&since, now, TimeForm::Short)
        )],
    };
    lines.extend(show_state_on_sidebar(tools, true));
    Ok(Outcome { lines })
}

/// Saves that the user is here, prints what `hub picks` prints, so the
/// user reads what went ahead without them, and takes the word away
/// off the sidebar row. Prints only `The user is here.` and writes
/// nothing when the user was here already or the file was unreadable.
///
/// # Errors
///
/// `HubError::File` when `away.json` cannot be written, with the
/// state unchanged.
pub fn run_back(tools: &Tools<'_>, now: &Zoned) -> Result<Outcome, HubError> {
    if away::stop_away(tools.state_folder, now)?.is_none() {
        return Ok(Outcome::from_line("The user is here."));
    }
    let mut outcome = picks::run_picks(tools)?;
    outcome.lines.extend(show_state_on_sidebar(tools, false));
    Ok(outcome)
}

/// Puts the count of open questions and the away state on the first
/// front hub's row, as `hub waiting` does. Returns the line to print
/// when that fails.
fn show_state_on_sidebar(tools: &Tools<'_>, away: bool) -> Option<String> {
    let result = read_open_questions(tools.cards)
        .map_err(HubError::from)
        .and_then(|questions| show_state_on_front_hub(tools, questions.len(), away));
    let error = result.err()?;
    Some(format!("Sidebar not set: {error}"))
}
