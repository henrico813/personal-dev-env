//! Runs `hub ask` and `hub answer`, which keep a question for the user
//! on its card. A pick is a question with a `Pick:` line under its
//! title, which names the choice its work goes on with before the user
//! answers. `find_problems` names the parts a question file needs.

use super::{Outcome, picks};
use crate::external::cards::{CardKey, OPEN_QUESTIONS, OpenItem, Stage};
use crate::shared::question_numbers::{NumberEntry, NumberFile, read_batch};
use crate::shared::questions::{
    FIELDS, IF_NO_REPLY, ItemState, LISTED_STAGES, PICK, RECOMMENDED, is_state_line,
    read_item_state, split_question,
};
use crate::shared::{HubError, Tools, away};

/// The card section an answered question moves to.
const DECISIONS: &str = "Decisions";

/// Adds the question in `text` to the card's Open Questions, where
/// `card` gives it a Q number and today's date. Prints a line such as
/// `DEMO-KB-007 asks 'Deploy tonight?'`. With `pick`, it adds a `Pick:`
/// line under the title, with the label the `Recommended:` line starts
/// with. The printed line then ends `, and goes on with pick A`.
/// Without `pick`, while the user is away, a second line says that the
/// question waits.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when `text` lacks a part the
/// user needs to decide or has a `Pick:` or `Held:` line, the card is
/// in a stage the hub lists no questions from, such as draft or done,
/// or the card already asks a question with the same title. With
/// `pick`, also when the `Recommended:` line names no choice as
/// `find_pick_label` reads it, or the user is here and the card is on
/// no live auto run's list. With `pick`, while the user is here, the
/// `is_on_live_run` error when Herdr, the runs folder or an
/// `approved.md` cannot be read.
pub fn run_ask(
    tools: &Tools<'_>,
    key: &CardKey,
    text: &str,
    pick: bool,
) -> Result<Outcome, HubError> {
    let question = read_question(text)?;
    let label = if pick {
        let label = find_pick_label(&question[1..]).ok_or_else(|| {
            HubError::NotDone(format!(
                "question '{}': the Recommended: line names no single choice, \
                 so it cannot be a pick; ask it without --pick",
                question[0]
            ))
        })?;
        Some(label)
    } else {
        None
    };
    let note = tools.cards.read_card(key)?;
    let stage = note.stage;
    let is_listed = stage.is_some_and(|stage| LISTED_STAGES.contains(&stage));
    if !is_listed {
        return Err(HubError::NotDone(format!(
            "{} is in {}; the hub lists questions only on todo, active, \
             in-review or blocked cards",
            key.as_str(),
            stage.map_or("an unknown stage", Stage::as_str)
        )));
    }
    // A rerun after a timeout or a handoff would otherwise add a copy
    // that stays listed after the user answers the first one.
    if let Some(open) = note
        .open_questions
        .iter()
        .find(|open| open.text == question[0])
    {
        return Err(HubError::NotDone(format!(
            "{} already asks '{}' as Q{}",
            key.as_str(),
            question[0],
            open.number
        )));
    }
    if label.is_some() {
        picks::refuse_pick_while_here(tools, key)?;
    }
    tools.cards.add_entry(
        key,
        OPEN_QUESTIONS,
        &format_entry(&question, label.as_deref()),
    )?;
    let asked = format!("{} asks '{}'", key.as_str(), question[0]);
    let mut outcome = Outcome::from_line(match label {
        Some(label) => format!("{asked}, and goes on with pick {label}"),
        None => asked,
    });
    // The tool never adds --pick itself, since some questions with a
    // recommended choice must wait, such as whether to merge.
    let user_is_away = away::is_user_away(tools.state_folder);
    if !pick && user_is_away {
        outcome.lines.push(
            "The user is away: this question waits. \
             Use --pick to build on the recommended choice."
                .to_owned(),
        );
    }
    Ok(outcome)
}

/// Moves the card's open question Q`number` to Decisions, with `answer`
/// as its last line. Prints a line such as
/// `DEMO-KB-007 Q3 answered 'Deploy tonight?': A`.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when `answer` is empty or
/// has a line break, or the card has no open question Q`number`.
/// `HubError::PartlyDone` when the answer was added and the question
/// still shows as open, since the second read or the removal failed,
/// or the answered item changed or cannot be told apart from another
/// open item after the first read.
pub fn run_answer(
    tools: &Tools<'_>,
    key: &CardKey,
    number: u32,
    answer: &str,
) -> Result<Outcome, HubError> {
    // `card` would read a second line as an entry or Log line of its own.
    if answer.trim().is_empty() || answer.contains(['\n', '\r']) {
        return Err(HubError::NotDone(
            "the answer must be one line of text".to_owned(),
        ));
    }
    let note = tools.cards.read_card(key)?;
    let Some(item) = note
        .open_questions
        .into_iter()
        .find(|item| item.number == number)
    else {
        return Err(HubError::NotDone(format!(
            "{} has no open question Q{number}",
            key.as_str()
        )));
    };
    // The `Q3 asked DATE:` head keeps the number taken, so `card add`
    // never gives it to a later question.
    let head = match item.asked {
        Some(day) => format!("Q{} asked {day}: {}", item.number, item.text),
        None => format!("Q{}: {}", item.number, item.text),
    };
    let mut decision = vec![head];
    decision.extend(item.lines.clone());
    decision.push(format!("Answer: {answer}"));

    // The answer goes in first, so a failed removal leaves the question
    // listed rather than losing it.
    tools
        .cards
        .add_entry(key, DECISIONS, &format_entry(&decision, None))?;
    let make_partly_done = |error: HubError| HubError::PartlyDone {
        done: format!("added the answer to {} {DECISIONS}", key.as_str()),
        error: Box::new(error),
    };
    // A hand-typed item has no `Q1:` head, so `card` numbers it after
    // every numbered item, the new Decisions line included, and Q1
    // becomes Q2. Read again and find the item by its text. Among equal
    // items, only the one that kept its number is surely the answered one.
    let now = tools
        .cards
        .read_card(key)
        .map_err(|error| make_partly_done(HubError::Card(error)))?;
    let is_same = |open: &&OpenItem| {
        open.asked == item.asked && open.text == item.text && open.lines == item.lines
    };
    let matches: Vec<&OpenItem> = now.open_questions.iter().filter(is_same).collect();
    let current = match matches.as_slice() {
        [only] => Some(*only),
        _ => matches.iter().copied().find(|open| open.number == number),
    };
    let Some(current) = current else {
        return Err(make_partly_done(HubError::NotDone(format!(
            "{} Q{number} changed since the hub read it, so '{}' stays open; \
             find its number with card show, then run \
             card edit {} \"Open Questions\" Q<n> --remove, never hub answer",
            key.as_str(),
            item.text,
            key.as_str()
        ))));
    };
    tools
        .cards
        .remove_question(key, current.number)
        .map_err(|error| make_partly_done(HubError::Card(error)))?;
    Ok(Outcome::from_line(format!(
        "{} Q{number} answered '{}': {answer}",
        key.as_str(),
        item.text
    )))
}

/// Records the user's reply to question number Q`number` on its card, as
/// `run_answer` does, and prints the echo, such as
/// `Q2 (DEMO-102) Old logs: delete them? -> A: delete them each night`.
/// The echo names the question, so a reply that hit the wrong one shows
/// at once. When the item is a pick, held or not, the echo ends with
/// how the answer compares to it, such as `(differs from the pick, A)`.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when no question holds
/// Q`number`, or its card no longer has it open under the title the
/// user saw. Otherwise as `run_answer`.
pub fn run_answer_number(
    tools: &Tools<'_>,
    number: u32,
    answer: &str,
) -> Result<Outcome, HubError> {
    let batch = read_batch(tools.state_folder, NumberFile::Questions)?;
    let Some(entry) = batch.find_number(number) else {
        return Err(HubError::NotDone(format!(
            "Q{number} is not in the list; run hub waiting and show it to the user"
        )));
    };
    let item = find_numbered_item(tools, &format!("Q{number}"), entry)?;
    run_answer(tools, &entry.key, entry.card_number, answer)?;
    let mut echo = format!(
        "Q{number} ({}) {} -> {}",
        entry.key.as_str(),
        entry.title,
        find_choice(&item.lines, answer)
    );
    let state = read_item_state(&item.lines);
    if let ItemState::Pick { choice } | ItemState::HeldPick { choice, .. } = state {
        echo.push(' ');
        echo.push_str(&compare_to_pick(&item.lines, answer, &choice));
    }
    Ok(Outcome::from_line(echo))
}

/// Records the user's reply to pick number P`number` on its card, as
/// `run_answer` does. Decisions keeps the item's `Pick:` lines above
/// `Answer:`. It prints the echo, such as `P2 (DEMO-102) Old logs -> B:
/// keep them (differs from the pick, A)`, so the hub sees at once that
/// the work must change.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when no pick holds
/// P`number`, its card no longer has it open under the title the user
/// saw, or the item now waits on the user, as a question or a held
/// pick. Otherwise as `run_answer`.
pub fn run_answer_pick(tools: &Tools<'_>, number: u32, answer: &str) -> Result<Outcome, HubError> {
    let batch = read_batch(tools.state_folder, NumberFile::Picks)?;
    let Some(entry) = batch.find_number(number) else {
        return Err(HubError::NotDone(format!(
            "P{number} is not in the list; run hub picks and show it to the user"
        )));
    };
    let item = find_numbered_item(tools, &format!("P{number}"), entry)?;
    let ItemState::Pick { choice } = read_item_state(&item.lines) else {
        return Err(HubError::NotDone(format!(
            "P{number} '{}' waits on the user now; answer it by the Q number \
             hub waiting shows",
            entry.title
        )));
    };
    run_answer(tools, &entry.key, entry.card_number, answer)?;
    Ok(Outcome::from_line(format!(
        "P{number} ({}) {} -> {} {}",
        entry.key.as_str(),
        entry.title,
        find_choice(&item.lines, answer),
        compare_to_pick(&item.lines, answer, &choice)
    )))
}

/// Returns the open item that `entry` numbers. `id`, such as `Q2` or
/// `P2`, names it in the error.
///
/// # Errors
///
/// `HubError::NotDone` when the card no longer has the item open under
/// the title the user saw.
fn find_numbered_item(
    tools: &Tools<'_>,
    id: &str,
    entry: &NumberEntry,
) -> Result<OpenItem, HubError> {
    let note = tools.cards.read_card(&entry.key)?;
    note.open_questions
        .into_iter()
        .find(|item| item.number == entry.card_number && item.text == entry.title)
        .ok_or_else(|| {
            HubError::NotDone(format!(
                "{id} '{}' is no longer open on {}; it may be answered already",
                entry.title,
                entry.key.as_str()
            ))
        })
}

/// Returns how `answer` compares to the pick, as `(same as the pick)`,
/// `(differs from the pick, A)` for another choice's label, or `(the
/// pick was A)` for any other answer, such as `B, but test first`.
fn compare_to_pick(lines: &[String], answer: &str, pick: &str) -> String {
    let label = answer.trim();
    if label == pick {
        return "(same as the pick)".to_owned();
    }
    let choices = split_question(lines).choices;
    if choices.iter().any(|choice| choice.label == label) {
        format!("(differs from the pick, {pick})")
    } else {
        format!("(the pick was {pick})")
    }
}

/// Returns `answer` as the echo shows it. A bare choice label, such as
/// `A`, gets its choice's text, as in `A: delete them each night`. Any
/// other answer, such as `A, but test first`, stays as given.
fn find_choice(lines: &[String], answer: &str) -> String {
    let label = answer.trim();
    let choices = split_question(lines).choices;
    match choices.iter().find(|choice| choice.label == label) {
        Some(choice) => format!("{label}: {}", choice.text),
        None => answer.to_owned(),
    }
}

/// Returns the choice label the `Recommended:` line of `lines` starts
/// with, in the choice's own letter case and followed by a comma,
/// period, colon, `)` or the line's end. `A, since ...` gives `A`, and
/// `A separate card` gives `None`. It is stricter than
/// `find_recommended`, which reads `A separate card` as choice A.
pub(super) fn find_pick_label(lines: &[String]) -> Option<String> {
    let parts = split_question(lines);
    let line = parts.recommended_line?;
    let line = line.trim();
    let label = &line[..line.find([',', '.', ':', ')']).unwrap_or(line.len())];
    parts
        .choices
        .into_iter()
        .find(|choice| choice.label == label)
        .map(|choice| choice.label)
}

/// Returns the question's title, then its other lines, blank lines
/// left out.
fn read_question(text: &str) -> Result<Vec<String>, HubError> {
    let mut lines = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty());
    let Some(title) = lines
        .next()
        .and_then(|line| line.strip_prefix("## "))
        .map(str::trim)
        .filter(|title| !title.is_empty())
    else {
        return Err(HubError::NotDone(
            "the question must start with a ## title line".to_owned(),
        ));
    };
    let mut question = vec![title.to_owned()];
    question.extend(lines.map(str::to_owned));
    let problems = find_problems(&question[1..]);
    if !problems.is_empty() {
        return Err(HubError::NotDone(format!(
            "question '{title}': {}",
            problems.join(", ")
        )));
    }
    Ok(question)
}

/// Lists each part the user needs to decide that `lines` lack, such as
/// `no Recommended: line`. Lines that start with a space carry on the
/// line above, so they are not parts. It adds one problem when any
/// line, indented or not, starts with `Pick:` or `Held:`, since a
/// question file may hold neither.
fn find_problems(lines: &[String]) -> Vec<String> {
    let starts: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|line| !line.starts_with(' '))
        .collect();
    let choice_count = starts.iter().filter(|line| line.starts_with("- ")).count();
    let has_question = starts
        .iter()
        .any(|line| !line.starts_with("- ") && !FIELDS.iter().any(|field| line.starts_with(field)));
    let mut problems = Vec::new();
    if !has_question {
        problems.push("no question line".to_owned());
    }
    if choice_count < 2 {
        problems.push("fewer than 2 choices".to_owned());
    }
    for field in [RECOMMENDED, IF_NO_REPLY] {
        if !starts.iter().any(|line| line.starts_with(field)) {
            problems.push(format!("no {field} line"));
        }
    }
    // An indented line counts too, since `hub` reads a `Pick:` line
    // right under the title whatever its indent.
    if lines.iter().any(|line| is_state_line(line.trim_start())) {
        problems
            .push("has a Pick: or Held: line; remove it and pass --pick to make a pick".to_owned());
    }
    problems
}

/// Returns `lines` as one card entry, with `pick` as a `Pick:` line
/// right under the title. Each line after the first starts with two
/// spaces, so `card` keeps the whole question as one entry.
fn format_entry(lines: &[String], pick: Option<&str>) -> String {
    let mut item = lines.to_vec();
    if let Some(label) = pick {
        item.insert(1, format!("{PICK} {label}"));
    }
    item.join("\n  ")
}
