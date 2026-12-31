//! Does the work of `hub timeline`.
//! It prints one card's state, then its Log lines and the hub's
//! events about it from the last 7 days.
//! `read_card_or_refuse` also serves `hub transcript --card`.

use jiff::Zoned;

use super::card_events::build_timeline;
use crate::board::read_card_state_lines;
use crate::external::cards::{CardError, CardKey, CardNote, Cards};
use crate::shared::{HubError, Outcome, Tools};

/// Prints the card's state as the board gives it now, then its
/// timeline oldest first, one line for each entry, or one JSON object
/// with `as_json`. A card the board does not show, such as a done one,
/// has no state line.
///
/// When the board cannot be read, as without Herdr, the state line is
/// left out and standard error says why.
///
/// # Errors
///
/// `HubError::NotDone` when no card has this key. `HubError::Card`
/// when the card cannot be read, and `HubError::File` when a run
/// folder cannot.
pub fn run_timeline(
    tools: &Tools<'_>,
    key: &CardKey,
    as_json: bool,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let note = read_card_or_refuse(tools.cards, key)?;
    let entries = build_timeline(key, &note, tools.runs_folder, now)?;
    let state = match read_card_state_lines(tools, key, now.time_zone()) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("hub: could not read the card's state: {error}");
            None
        }
    };
    let state_line = state.map(|state| if as_json { state.json } else { state.text });
    let entry_lines = entries.iter().map(|entry| {
        if as_json {
            entry.to_json().to_string()
        } else {
            entry.format_line()
        }
    });
    let lines = state_line.into_iter().chain(entry_lines).collect();
    Ok(Outcome { lines })
}

/// Reads the card's note, and refuses a key no card has with
/// `HubError::NotDone`, so the command exits 3 and not 1 as other
/// `card` failures do.
pub(crate) fn read_card_or_refuse(cards: &dyn Cards, key: &CardKey) -> Result<CardNote, HubError> {
    match cards.read_card(key) {
        Ok(note) => Ok(note),
        Err(CardError::NoCard(key)) => Err(HubError::NotDone(format!("no card {}", key.as_str()))),
        Err(error) => Err(HubError::Card(error)),
    }
}
