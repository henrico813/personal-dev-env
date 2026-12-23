//! Runs `hub away` and `hub back`, which save whether the user is
//! away and show it on the first front hub's sidebar row. That hub is
//! the one the "go to" list shows first. A hub runs the two commands
//! only on the user's word.

use jiff::Zoned;

use super::waiting::show_count_and_away_on_hub;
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
    // Going away must not fail on Herdr, so `away.json` gets no name
    // when this session's name cannot be read.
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
    lines.extend(sync_away_on_sidebar(tools, true));
    Ok(Outcome { lines })
}

/// Saves that the user is here and prints what `hub picks` prints, so
/// the user reads what went ahead without them. It then takes the word
/// `away` off the sidebar row. When the user was here already, or
/// `away.json` was unreadable, it prints only `The user is here.` and
/// writes nothing.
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
    outcome.lines.extend(sync_away_on_sidebar(tools, false));
    Ok(outcome)
}

/// Puts the count of open questions and the away state on the first
/// front hub's row, as `hub waiting` does. Returns the line to print
/// when that fails.
fn sync_away_on_sidebar(tools: &Tools<'_>, user_is_away: bool) -> Option<String> {
    let result = read_open_questions(tools.cards)
        .map_err(HubError::from)
        .and_then(|questions| show_count_and_away_on_hub(tools, questions.len(), user_is_away));
    let error = result.err()?;
    Some(format!("Sidebar not set: {error}"))
}
