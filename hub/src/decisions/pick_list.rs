//! Does the work of `hub picks` and its subcommands. The subcommands
//! are `hub picks add` and `hub picks change`. A pick is an Open
//! Questions item with a `Pick:` line, and its first `Pick:` line
//! names the choice the work is built on. The item stays on the card
//! until the user answers it.

use super::asking::find_pick_label;
use crate::auto;
use crate::decisions::question_numbers::{NumberFile, give_and_save_numbers};
use crate::decisions::questions::{
    ItemState, OpenQuestion, PICK, QuestionParts, read_item_state, read_open_items, split_question,
    strip_state_lines,
};
use crate::external::cards::{CardError, CardKey, OpenItem};
use crate::presence::away_file;
use crate::sessions::facts;
use crate::shared::Outcome;
use crate::shared::{HubError, Tools};

/// Gives the picks numbers P1 to P9 and prints the picks list. The list
/// starts with a count line. Each pick follows as a
/// `**P1. TITLE (KEY, asked 2026-12-14)**` line, a `Went ahead on A.`
/// line and its question. A `Reply like` line ends it. Past P9, a
/// `Not shown` line counts the rest. With no pick, the list is only
/// `No pick went ahead without you.` The numbers are kept in
/// `picks.json`, the same in every hub on this PC, so a reply key such
/// as `P1B` names one pick.
///
/// A failed card read or number write prints one line and changes
/// nothing, as `hub waiting` does.
pub fn run_picks(tools: &Tools<'_>) -> Result<Outcome, HubError> {
    let picks = match read_open_items(tools.cards) {
        Ok(items) => items.picks,
        Err(error) => {
            return Ok(Outcome::from_line(format!(
                "Picks could not be read: {error}"
            )));
        }
    };
    // A pick is always a card's item, so no session question gets a P number.
    let batch = match give_and_save_numbers(tools.state_folder, NumberFile::Picks, &picks, &[]) {
        Ok(batch) => batch,
        Err(error) => {
            return Ok(Outcome::from_line(format!(
                "Pick numbers could not be saved: {error}"
            )));
        }
    };
    let mut shown: Vec<(u8, &OpenQuestion)> = picks
        .iter()
        .filter_map(|pick| Some((batch.find_card_question(pick)?.number, pick)))
        .collect();
    shown.sort_by_key(|(number, _)| *number);
    let lines = format_picks(&shown, picks.len() - shown.len());
    Ok(Outcome { lines })
}

/// Returns the line that counts the picks, such as `2 picks went ahead
/// without you.` `hub waiting` prints it after its questions.
pub(crate) fn format_pick_count_line(count: usize) -> String {
    match count {
        1 => "1 pick went ahead without you.".to_owned(),
        count => format!("{count} picks went ahead without you."),
    }
}

/// Returns the lines `run_picks` prints. `shown` holds the numbered
/// picks, and `unshown` counts the picks past P9.
fn format_picks(shown: &[(u8, &OpenQuestion)], unshown: usize) -> Vec<String> {
    let Some((first, first_pick)) = shown.first() else {
        return vec!["No pick went ahead without you.".to_owned()];
    };
    let mut lines = vec![format_pick_count_line(shown.len() + unshown)];
    for (number, pick) in shown {
        let asked = match pick.asked_on {
            Some(date) => format!("asked {date}"),
            None => "undated".to_owned(),
        };
        lines.push(String::new());
        lines.push(format!(
            "**P{number}. {} ({}, {asked})**",
            pick.title,
            pick.key.as_str()
        ));
        lines.push(format_went_ahead(&split_question(&pick.lines)));
        lines.extend(strip_state_lines(&pick.lines).iter().cloned());
    }
    lines.push(String::new());
    if unshown > 0 {
        let plural = if unshown == 1 { "" } else { "s" };
        lines.push(format!(
            "Not shown: {unshown} pick{plural}, shown once P1 to P9 are answered."
        ));
    }
    lines.push(format_reply_line(*first, first_pick));
    lines
}

/// Returns `Went ahead on B.` When the item has a second `Pick:` line,
/// `A hub changed the pick from A.` follows, so the user knows a hub
/// switched it.
fn format_went_ahead(parts: &QuestionParts) -> String {
    let choice = parts.pick.as_deref().unwrap_or_default();
    match &parts.changed_from {
        Some(old) => format!("Went ahead on {choice}. A hub changed the pick from {old}."),
        None => format!("Went ahead on {choice}."),
    }
}

/// Returns the reply line for pick P`number`, such as ``Reply like
/// `P1B` to change one, or `P1A` to keep it.``, where A is the pick and
/// B its first other choice.
fn format_reply_line(number: u8, pick: &OpenQuestion) -> String {
    let parts = split_question(&pick.lines);
    let kept = parts.pick.unwrap_or_default();
    let other = parts.choices.iter().find(|choice| choice.label != kept);
    match other {
        Some(other) => format!(
            "Reply like `P{number}{}` to change one, or `P{number}{kept}` to keep it.",
            other.label
        ),
        None => format!("Reply like `P{number}{kept}` to keep it."),
    }
}

/// Turns the card's open question Q`number` into a pick, with the label
/// its `Recommended:` line starts with. It prints a line such as
/// `DEMO-KB-007 Q3 'Deploy tonight?' goes on with pick A`.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when the user is here and
/// the card is on no live auto run's list, the card has no open
/// question Q`number`, the item has a `Pick:` line already, it has a
/// `Held:` line, as `hub ask --wait` adds one, or its `Recommended:`
/// line names no choice as `find_pick_label` reads it.
/// While the user is here, the `is_on_live_run` error when Herdr, the
/// runs folder or an `approved.md` cannot be read.
pub fn run_picks_add(tools: &Tools<'_>, key: &CardKey, number: u32) -> Result<Outcome, HubError> {
    refuse_pick_while_here(tools, key)?;
    let item = find_open_item(tools, key, number)?;
    // A second `Pick:` line would read as a change from the first,
    // and only `hub picks change` logs a change.
    let parts = split_question(&item.lines);
    if parts.pick.is_some() {
        return Err(HubError::NotDone(format!(
            "{} Q{number} has a Pick: line already",
            key.as_str()
        )));
    }
    // `hub ask --wait` kept the reason, such as `merge`, since only
    // the user decides this question.
    if let Some(held) = parts.held {
        return Err(HubError::NotDone(format!(
            "{} Q{number} waits for the user: {held}. It cannot be a pick.",
            key.as_str()
        )));
    }
    let Some(label) = find_pick_label(&item.lines) else {
        return Err(HubError::NotDone(format!(
            "{} Q{number}: the Recommended: line names no single choice, \
             so it cannot be a pick",
            key.as_str()
        )));
    };
    tools
        .cards
        .add_question_line(key, number, &item.text, &format!("{PICK} {label}"))?;
    Ok(Outcome::from_line(format!(
        "{} Q{number} '{}' goes on with pick {label}",
        key.as_str(),
        item.text
    )))
}

/// Changes the pick of the card's item Q`number` to the choice `label`
/// and prints a line such as `DEMO-KB-007 Q3 'Deploy tonight?' now goes
/// on with pick B, changed from A`. It adds `Pick: B` under the item's
/// title, above its other lines, then the Log note `pick-changed: Q3
/// from A to B by <name>: <reason>`, with this session's Herdr name.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when `reason` is empty or has
/// a line break, the card is on no live auto run's list, this
/// session's pane has no Herdr name, the card has no open question
/// Q`number`, the item is no pick, or `label` is no choice of the
/// question or is the pick already. The `is_on_live_run` error when
/// Herdr, the runs folder or an `approved.md` cannot be read. It also
/// returns any other `find_own_agent` error. `HubError::PartlyDone`
/// when the `Pick:` line was added and the note failed. `hub` then
/// exits 1, the exit code of a `card` failure.
pub fn run_picks_change(
    tools: &Tools<'_>,
    key: &CardKey,
    number: u32,
    label: &str,
    reason: &str,
) -> Result<Outcome, HubError> {
    // `card note` writes the reason into the Log as given, so a second
    // line would read as a Log line of its own.
    let is_blank = reason.trim().is_empty();
    let has_line_break = reason.contains(['\n', '\r']);
    if is_blank || has_line_break {
        return Err(HubError::NotDone(
            "the reason must be one line of text".to_owned(),
        ));
    }
    // Only an auto hub checks the picks its workers file. A kanban hub
    // files its own picks, so a change by it would be checked by no
    // second session.
    if !auto::is_on_live_run(tools, key)? {
        return Err(HubError::NotDone(format!(
            "{} is on no live auto run's list: only an auto hub changes a pick.",
            key.as_str()
        )));
    }
    // The Log note names who changed the pick, so the caller is found
    // before any write.
    let caller = facts::find_own_agent(tools, tools.own_session)?.name;
    let item = find_open_item(tools, key, number)?;
    let old = match read_item_state(&item.lines) {
        ItemState::Pick { choice } | ItemState::HeldPick { choice, .. } => choice,
        ItemState::Question => {
            return Err(HubError::NotDone(format!(
                "{} Q{number} is no pick",
                key.as_str()
            )));
        }
    };
    if label == old {
        return Err(HubError::NotDone(format!(
            "{} Q{number} goes on with pick {old} already",
            key.as_str()
        )));
    }
    let choices = split_question(&item.lines).choices;
    if !choices.iter().any(|choice| choice.label == label) {
        return Err(HubError::NotDone(format!(
            "{} Q{number} has no choice {label}",
            key.as_str()
        )));
    }

    // The `Pick:` line goes in before the Log note, so a failed write
    // leaves no note about a change that never happened.
    tools
        .cards
        .add_question_line(key, number, &item.text, &format!("{PICK} {label}"))?;
    let line = format!(
        "{} Q{number} '{}' now goes on with pick {label}, changed from {old}",
        key.as_str(),
        item.text
    );
    let note = format!("pick-changed: Q{number} from {old} to {label} by {caller}: {reason}");
    if let Err(error) = tools.cards.add_note(key, &note) {
        return Err(HubError::PartlyDone {
            done: line,
            error: Box::new(HubError::Card(CardError::Failed(format!(
                "the Log note was not added: {error}"
            )))),
        });
    }
    Ok(Outcome::from_line(line))
}

/// Refuses a new pick on `key` while the user is here and the card is
/// on no live auto run's list. So a card on no auto run takes a pick
/// only while the user is away. An unreadable `away.json` counts as
/// here.
///
/// # Errors
///
/// `HubError::NotDone` with `The user is here: ask a plain question.
/// Picks are for auto runs and for while the user is away.` What
/// `is_on_live_run` returns when the live runs cannot be read.
pub(super) fn refuse_pick_while_here(tools: &Tools<'_>, key: &CardKey) -> Result<(), HubError> {
    // While away, a pick costs one file read and no Herdr call.
    if away_file::is_user_away(tools.state_folder) {
        return Ok(());
    }
    if auto::is_on_live_run(tools, key)? {
        return Ok(());
    }
    Err(HubError::NotDone(
        "The user is here: ask a plain question. \
         Picks are for auto runs and for while the user is away."
            .to_owned(),
    ))
}

/// Returns the card's open question Q`number`.
fn find_open_item(tools: &Tools<'_>, key: &CardKey, number: u32) -> Result<OpenItem, HubError> {
    let note = tools.cards.read_card(key)?;
    note.open_questions
        .into_iter()
        .find(|item| item.number == number)
        .ok_or_else(|| {
            HubError::NotDone(format!("{} has no open question Q{number}", key.as_str()))
        })
}
