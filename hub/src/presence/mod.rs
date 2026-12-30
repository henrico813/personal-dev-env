//! Saves whether the user is away.
//!
//! Does the work of `hub away` and `hub back`, which save whether the
//! user is away and show it on the first front hub's sidebar row. That
//! hub is the one the "go to" list shows first. A hub runs the two
//! commands only on the user's word.

pub(crate) mod away_file;

use jiff::Zoned;

use crate::decisions::asking::find_pick_label;
use crate::decisions::pick_list;
use crate::decisions::questions::{ItemState, read_item_state, read_open_items, split_question};
use crate::decisions::waiting_list::{count_waits, show_count_and_away_on_hub};
use crate::sessions::facts;
use crate::shared::Outcome;
use crate::shared::{HubError, Tools};
use away_file::{AwayStart, TimeForm, format_away_time};

/// Saves that the user is away since `now` and prints
/// `Away since 17:51.`, or keeps the saved time and prints
/// `Already away since 17:51.` It adds a line when it replaced an
/// unreadable `away.json`, then the list `list_pick_candidates` makes,
/// and a last line when the sidebar write fails.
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
    let mut lines = match away_file::start_away(tools.state_folder, set_by.as_deref(), now)? {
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
    lines.extend(list_pick_candidates(tools));
    lines.extend(sync_away_on_sidebar(tools, now, true));
    Ok(Outcome { lines })
}

/// Returns the lines that list each open question whose `Recommended:`
/// line names one choice, as `find_pick_label` reads it, such as
/// `- DEMO-KB-007 Q3 Deploy tonight? (pick A)`. A question asked while
/// the user was here waits until a hub runs `hub picks add` on it, and
/// only the hub can tell which ones must still wait. A question with
/// a `Held:` line is left out, since `hub ask --wait` said the user
/// decides it. Returns no line when no question can become a pick, and
/// one line when the cards cannot be read.
fn list_pick_candidates(tools: &Tools<'_>) -> Vec<String> {
    let questions = match read_open_items(tools.cards) {
        Ok(items) => items.questions,
        Err(error) => return vec![format!("Open questions could not be read: {error}")],
    };
    // A held pick is listed with the questions, but it went ahead already.
    let candidates: Vec<String> = questions
        .iter()
        .filter(|question| read_item_state(&question.lines) == ItemState::Question)
        .filter(|question| split_question(&question.lines).held.is_none())
        .filter_map(|question| {
            let label = find_pick_label(&question.lines)?;
            Some(format!(
                "- {} {} (pick {label})",
                question.format_id(),
                question.title
            ))
        })
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    // Each fixed line fits the 40 columns of a phone screen.
    let mut lines = vec!["Questions that can go on as picks:".to_owned()];
    lines.extend(candidates);
    lines.push("For each one that need not wait, run".to_owned());
    lines.push("hub picks add KEY Q<n>.".to_owned());
    lines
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
    if away_file::stop_away(tools.state_folder, now)?.is_none() {
        return Ok(Outcome::from_line("The user is here."));
    }
    let mut outcome = pick_list::run_picks(tools)?;
    outcome
        .lines
        .extend(sync_away_on_sidebar(tools, now, false));
    Ok(outcome)
}

/// Puts the wait list's count and the away state on the first front
/// hub's row, as `hub waiting` does. Returns the line to print when
/// that fails.
fn sync_away_on_sidebar(tools: &Tools<'_>, now: &Zoned, user_is_away: bool) -> Option<String> {
    let result = count_waits(tools, now).and_then(|count| {
        show_count_and_away_on_hub(tools, count, user_is_away).map_err(|error| error.to_string())
    });
    let reason = result.err()?;
    Some(format!("Sidebar not set: {reason}"))
}
