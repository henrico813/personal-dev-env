//! Does the work of `hub ask` and `hub answer`. They keep a question
//! for the user on its card, or in the session waits file when no card
//! can hold it. A pick is a question with a `Pick:` line under its
//! title, which names the choice its work goes on with before the user
//! answers. `find_problems` names the parts a question file needs.

use std::path::Path;

use jiff::Zoned;

use super::pick_list;
use crate::decisions::question_numbers::{NumberFile, NumberedItem, read_batch};
use crate::decisions::questions::{
    FIELDS, HELD, IF_NO_REPLY, ItemState, LISTED_STAGES, PICK, RECOMMENDED, is_state_line,
    read_item_state, split_question,
};
use crate::decisions::waits::{
    SessionWait, SessionWaitKind, WaitEnd, close_session_wait, read_session_waits,
    save_session_wait, sync_marks_or_warn,
};
use crate::external::cards::{CardKey, OPEN_QUESTIONS, OpenItem, Stage};
use crate::external::herdr::Agent;
use crate::presence::away_file;
use crate::sessions::facts;
use crate::shared::Outcome;
use crate::shared::gate_record;
use crate::shared::{AgentName, HubError, Tools};

/// The card section an answered question moves to.
const DECISIONS: &str = "Decisions";

/// Whether `run_ask` files the question as a pick, whose work goes on
/// with the recommended choice before the user answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskMode {
    /// A pick while the user is away and the `Recommended:` line names
    /// one choice. Otherwise a plain question, which waits.
    PickWhileAway,
    /// A pick whether the user is here or away, as `--pick` asks.
    Pick,
    /// A plain question that waits even while the user is away, as
    /// `--wait` asks. Its item keeps the reason in a `Held:` line, so
    /// `hub away` and `hub picks add` never make it a pick later.
    Wait(WaitReason),
}

/// Why a question waits for the user even while they are away. These
/// are the high-risk kinds the user decides themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum WaitReason {
    /// A merge of a pull request
    Merge,
    /// An approval tap, such as a request to open or edit a pull request
    Approval,
    /// A delete of the user's data
    Delete,
    /// A secret or a sign-in step
    Secret,
    /// A change to how saved data is laid out
    DataShape,
    /// A change to rules.md or another standing rule
    Rule,
}

impl WaitReason {
    /// Returns the reason as `--wait` takes it and as the item's
    /// `Held:` line keeps it, such as `data-shape`.
    fn as_word(self) -> &'static str {
        match self {
            WaitReason::Merge => "merge",
            WaitReason::Approval => "approval",
            WaitReason::Delete => "delete",
            WaitReason::Secret => "secret",
            WaitReason::DataShape => "data-shape",
            WaitReason::Rule => "rule",
        }
    }

    /// Returns what the question asks about, as `hub ask` prints it,
    /// such as `a merge`.
    fn describe(self) -> &'static str {
        match self {
            WaitReason::Merge => "a merge",
            WaitReason::Approval => "an approval",
            WaitReason::Delete => "a delete",
            WaitReason::Secret => "a secret or sign-in",
            WaitReason::DataShape => "a data-shape change",
            WaitReason::Rule => "a rule change",
        }
    }
}

/// Adds the question in `text` to the card's Open Questions, where
/// `card` gives it a Q number and today's date. Prints a line such as
/// `DEMO-KB-007 asks 'Deploy tonight?'`. When `mode` makes it a pick,
/// as `choose_pick_label` says, it adds a `Pick:` line under the title
/// with the label the `Recommended:` line starts with. The printed
/// line then ends `, and goes on with pick A`. With `AskMode::Wait`
/// it adds a `Held:` line there instead, such as `Held: merge`, whether
/// the user is here or away. While the user is away, a second line
/// says whether the work goes on, unless `mode` is `AskMode::Pick`.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when `text` lacks a part the
/// user needs to decide or has a `Pick:` or `Held:` line, the card is
/// in a stage the hub lists no questions from, such as draft or done,
/// or the card already asks a question with the same title. With
/// `AskMode::Pick`, also when the `Recommended:` line names no choice
/// as `find_pick_label` reads it, or the user is here and the card is
/// on no live auto run's list. With `AskMode::Pick`, while the user is
/// here, the `is_on_live_run` error when Herdr, the runs folder or an
/// `approved.md` cannot be read.
pub fn run_ask(
    tools: &Tools<'_>,
    key: &CardKey,
    text: &str,
    mode: AskMode,
) -> Result<Outcome, HubError> {
    let question = read_question(text)?;
    refuse_incomplete_question(&question, &format!("question '{}'", question[0]))?;
    let user_is_away = away_file::is_user_away(tools.state_folder);
    let label = choose_pick_label(&question, mode, user_is_away)?;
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
        pick_list::refuse_pick_while_here(tools, key)?;
    }
    let state_line = match (&label, mode) {
        (Some(label), _) => Some(format!("{PICK} {label}")),
        (None, AskMode::Wait(reason)) => Some(format!("{HELD} {}", reason.as_word())),
        (None, AskMode::Pick | AskMode::PickWhileAway) => None,
    };
    tools.cards.add_entry(
        key,
        OPEN_QUESTIONS,
        &format_entry(&question, state_line.as_deref()),
    )?;
    let asked = format!("{} asks '{}'", key.as_str(), question[0]);
    let mut outcome = Outcome::from_line(match &label {
        Some(label) => format!("{asked}, and goes on with pick {label}"),
        None => asked,
    });
    if user_is_away {
        outcome
            .lines
            .extend(describe_away_filing(mode, label.as_deref()));
    }
    Ok(outcome)
}

/// Returns the choice `run_ask` files as the pick, or `None` for a
/// plain question. While the user is away, `AskMode::PickWhileAway`
/// takes the choice the `Recommended:` line names. When that line
/// names none, the question waits, since its asker asked for no pick.
///
/// # Errors
///
/// `HubError::NotDone` for `AskMode::Pick` when the `Recommended:` line
/// names no single choice.
fn choose_pick_label(
    question: &[String],
    mode: AskMode,
    user_is_away: bool,
) -> Result<Option<String>, HubError> {
    match mode {
        AskMode::Pick => {
            let label = find_pick_label(&question[1..]).ok_or_else(|| {
                HubError::NotDone(format!(
                    "question '{}': the Recommended: line names no single choice, \
                     so it cannot be a pick; ask it without --pick",
                    question[0]
                ))
            })?;
            Ok(Some(label))
        }
        AskMode::PickWhileAway if user_is_away => Ok(find_pick_label(&question[1..])),
        AskMode::PickWhileAway | AskMode::Wait(_) => Ok(None),
    }
}

/// Returns the lines `run_ask` adds while the user is away, which say
/// whether the work goes on and why. Each line fits a 37-column phone
/// card. `AskMode::Pick` gets none, since its asker chose the pick.
fn describe_away_filing(mode: AskMode, label: Option<&str>) -> Vec<String> {
    match (mode, label) {
        (AskMode::Pick, _) => Vec::new(),
        (AskMode::Wait(reason), _) => vec![
            "The user is away, but this waits, as".to_owned(),
            format!("it asks about {}.", reason.describe()),
        ],
        (AskMode::PickWhileAway, Some(label)) => vec![
            "The user is away, so the work goes".to_owned(),
            format!("on with {label} until the user answers."),
        ],
        (AskMode::PickWhileAway, None) => vec![
            "The user is away, but this waits.".to_owned(),
            "Recommended: names no single choice.".to_owned(),
        ],
    }
}

/// Saves the question in `text` as a session question of the session
/// `name`, for a question no card can hold. Prints a line with the
/// wait's ID, such as `docs-fix asks 'Deploy tonight?' (wait sq:7)`.
///
/// # Errors
///
/// `HubError::NotDone`, saving nothing, when `text` lacks a part
/// `run_ask` asks for, Herdr lists no session `name`, or the session
/// already asks a question with this title. Herdr's error when its
/// read fails. `HubError::File` as `save_session_wait`.
pub fn run_ask_session(
    tools: &Tools<'_>,
    name: &AgentName,
    text: &str,
    run: Option<&Path>,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let question = read_question(text)?;
    refuse_incomplete_question(&question, "question lacks choices or a recommendation")?;
    let agent = find_session(tools, name)?;
    let wait = SessionWait {
        id: String::new(),
        kind: SessionWaitKind::Question,
        session: agent.name.clone(),
        pane_id: agent.pane_id,
        text: question[0].clone(),
        question: Some(text.to_owned()),
        asked_at: now.timestamp(),
        by: facts::find_own_name(tools),
        run: run.map(Path::to_path_buf),
        gone: false,
    };
    let id = save_session_wait(tools.state_folder, wait)?;
    let mut outcome =
        Outcome::from_line(format!("{} asks '{}' (wait {id})", agent.name, question[0]));
    outcome
        .lines
        .extend(sync_marks_or_warn(tools, now.timestamp()));
    Ok(outcome)
}

/// Returns the session `name` as Herdr lists it.
///
/// # Errors
///
/// `HubError::NotDone` when Herdr lists no such session, and Herdr's
/// error when its read fails.
pub(crate) fn find_session(tools: &Tools<'_>, name: &AgentName) -> Result<Agent, HubError> {
    match tools.herdr.get_agent(name.as_str()).map_err(HubError::from) {
        Err(error) if facts::is_missing_session(&error) => Err(HubError::NotDone(format!(
            "no such session: {}",
            name.as_str()
        ))),
        found => found,
    }
}

/// The user's reply to a session question.
pub enum WaitReply {
    /// The answer, one line.
    Answer(String),
    /// Why the question ends with no answer, one line.
    Drop(String),
}

/// Records the user's reply to the session question with `id`, such
/// as `sq:7`, in the wait log, then ends the wait and prints a line
/// such as `sq:7 (docs-fix) Deploy tonight? -> A`. It never looks the
/// session up in Herdr, so it works for a session that is gone.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when the reply is blank or
/// has a line break, `id` is not a session question's, or no wait has
/// it. `HubError::File` when a wait file cannot be read or written.
pub fn run_answer_wait(
    tools: &Tools<'_>,
    id: &str,
    answer: WaitReply,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let wait = close_session_question(tools, id, &answer, now)?;
    let reply = match &answer {
        WaitReply::Answer(answer) => format!("-> {}", answer.trim()),
        WaitReply::Drop(reason) => format!("dropped: {}", reason.trim()),
    };
    let mut outcome = Outcome::from_line(format!("{id} ({}) {} {reply}", wait.session, wait.text));
    outcome
        .lines
        .extend(sync_marks_or_warn(tools, now.timestamp()));
    Ok(outcome)
}

/// Ends the session question with `id` and returns its record. The
/// wait log gets `answer` before the record goes.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when the answer or the drop
/// reason is blank or has a line break, `id` is not a session
/// question's, or no wait has it. `HubError::File` as
/// `close_session_wait`.
fn close_session_question(
    tools: &Tools<'_>,
    id: &str,
    answer: &WaitReply,
    now: &Zoned,
) -> Result<SessionWait, HubError> {
    if !id.starts_with("sq:") {
        return Err(HubError::NotDone(format!(
            "{id} is not a session question; end a flag with hub unflag <name> --why"
        )));
    }
    let (reply, word) = match answer {
        WaitReply::Answer(answer) => (answer.trim(), "answer"),
        WaitReply::Drop(reason) => (reason.trim(), "drop reason"),
    };
    let is_blank = reply.is_empty();
    let has_line_break = reply.contains(['\n', '\r']);
    // The echo prints the reply on one line.
    if is_blank || has_line_break {
        return Err(HubError::NotDone(format!(
            "the {word} must be one line of text"
        )));
    }
    let end = match answer {
        WaitReply::Answer(_) => WaitEnd::Answered(reply.to_owned()),
        WaitReply::Drop(_) => WaitEnd::Dropped(reply.to_owned()),
    };
    let by = facts::find_own_name(tools);
    close_session_wait(tools.state_folder, id, end, &by, now.timestamp())?.ok_or_else(|| {
        HubError::NotDone(format!(
            "no session question {id} waits; run hub waiting for the open ones"
        ))
    })
}

/// Moves the card's open question Q`number` to Decisions, with `answer`
/// as its last line. Prints a line such as
/// `DEMO-KB-007 Q3 answered 'Deploy tonight?': A`. Once the answer is on
/// the card, `now` goes in the card's gate record, if it has one, so the
/// gate waits for the worker's next report.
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
    now: &Zoned,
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
    // Saved before the rest can fail, since the answer is on the card.
    let time_saved = gate_record::save_answer_time(tools.state_folder, key, now.timestamp());
    let make_partly_done = |error: HubError| HubError::PartlyDone {
        done: format!("added the answer to {} {DECISIONS}", key.as_str()),
        error: Box::new(error),
    };
    // A hand-typed item has no `Q1:` head, so `card` numbers it after
    // every numbered item, the new Decisions line included, and Q1
    // becomes Q2. Read again and find the item by its text. Among equal
    // items, only the one that kept its number is surely the answered one.
    let after = tools
        .cards
        .read_card(key)
        .map_err(|error| make_partly_done(HubError::Card(error)))?;
    let is_same = |open: &&OpenItem| {
        open.asked == item.asked && open.text == item.text && open.lines == item.lines
    };
    let matches: Vec<&OpenItem> = after.open_questions.iter().filter(is_same).collect();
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
    let mut outcome = Outcome::from_line(format!(
        "{} Q{number} answered '{}': {answer}",
        key.as_str(),
        item.text
    ));
    if let Err(error) = time_saved {
        let line = format!("{} answer time not saved: {error}", key.as_str());
        outcome.lines.push(line);
    }
    Ok(outcome)
}

/// Records the user's reply to question number Q`number`, as
/// `run_answer` does, and prints the echo, such as
/// `Q2 (DEMO-102) Old logs: delete them? -> A: delete them each night`.
/// The echo names the question, so a reply that hit the wrong one shows
/// at once. When the item is a pick, held or not, the echo ends with
/// how the answer compares to it, such as `(differs from the pick, A)`.
///
/// When Q`number` names a session question, the reply goes to the
/// wait log and the wait ends, as `run_answer_wait` does. The echo
/// then names the session in place of a card, such as
/// `Q2 (docs-fix) Deploy tonight? -> A: yes`.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when no question holds
/// Q`number`, or its card or the session waits file no longer has it
/// open under the title the user saw. Otherwise as `run_answer`, or
/// as `run_answer_wait` for a session question.
pub fn run_answer_number(
    tools: &Tools<'_>,
    number: u32,
    answer: &str,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let batch = read_batch(tools.state_folder, NumberFile::Questions)?;
    let Some(entry) = batch.find_number(number) else {
        return Err(HubError::NotDone(format!(
            "Q{number} is not in the list; run hub waiting and show it to the user"
        )));
    };
    let id = format!("Q{number}");
    let (key, card_number) = match &entry.item {
        NumberedItem::CardItem { key, card_number } => (key, *card_number),
        NumberedItem::SessionQuestion { wait_id } => {
            let wait = find_numbered_session_question(tools, &id, wait_id, &entry.title)?;
            let reply = WaitReply::Answer(answer.to_owned());
            close_session_question(tools, wait_id, &reply, now)?;
            let mut outcome = Outcome::from_line(format!(
                "Q{number} ({}) {} -> {}",
                wait.session,
                wait.text,
                find_choice(&wait.list_question_lines(), answer)
            ));
            outcome
                .lines
                .extend(sync_marks_or_warn(tools, now.timestamp()));
            return Ok(outcome);
        }
    };
    let item = find_numbered_item(tools, &id, key, card_number, &entry.title)?;
    let answered = run_answer(tools, key, card_number, answer, now)?;
    let mut echo = format!(
        "Q{number} ({}) {} -> {}",
        key.as_str(),
        entry.title,
        find_choice(&item.lines, answer)
    );
    let state = read_item_state(&item.lines);
    if let ItemState::Pick { choice } | ItemState::HeldPick { choice, .. } = state {
        echo.push(' ');
        echo.push_str(&compare_to_pick(&item.lines, answer, &choice));
    }
    let mut outcome = Outcome::from_line(echo);
    // Keeps the warnings after `run_answer`'s first line.
    outcome.lines.extend(answered.lines.into_iter().skip(1));
    Ok(outcome)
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
pub fn run_answer_pick(
    tools: &Tools<'_>,
    number: u32,
    answer: &str,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let batch = read_batch(tools.state_folder, NumberFile::Picks)?;
    let Some(entry) = batch.find_number(number) else {
        return Err(HubError::NotDone(format!(
            "P{number} is not in the list; run hub picks and show it to the user"
        )));
    };
    // `hub picks` numbers card items only, so this refusal needs a
    // `picks.json` that was changed by hand.
    let NumberedItem::CardItem { key, card_number } = &entry.item else {
        return Err(HubError::NotDone(format!(
            "P{number} '{}' is not a pick on a card; run hub picks and show it to the user",
            entry.title
        )));
    };
    let id = format!("P{number}");
    let item = find_numbered_item(tools, &id, key, *card_number, &entry.title)?;
    let ItemState::Pick { choice } = read_item_state(&item.lines) else {
        return Err(HubError::NotDone(format!(
            "P{number} '{}' waits on the user now; answer it by the Q number \
             hub waiting shows",
            entry.title
        )));
    };
    let answered = run_answer(tools, key, *card_number, answer, now)?;
    let mut outcome = Outcome::from_line(format!(
        "P{number} ({}) {} -> {} {}",
        key.as_str(),
        entry.title,
        find_choice(&item.lines, answer),
        compare_to_pick(&item.lines, answer, &choice)
    ));
    outcome.lines.extend(answered.lines.into_iter().skip(1));
    Ok(outcome)
}

/// Returns the open item of card `key` that a number entry names by
/// `card_number` and `title`. `id`, such as `Q2` or `P2`, names it in
/// the error.
///
/// # Errors
///
/// `HubError::NotDone` when the card no longer has the item open under
/// the title the user saw.
fn find_numbered_item(
    tools: &Tools<'_>,
    id: &str,
    key: &CardKey,
    card_number: u32,
    title: &str,
) -> Result<OpenItem, HubError> {
    let note = tools.cards.read_card(key)?;
    note.open_questions
        .into_iter()
        .find(|item| item.number == card_number && item.text == title)
        .ok_or_else(|| {
            HubError::NotDone(format!(
                "{id} '{title}' is no longer open on {}; it may be answered already",
                key.as_str()
            ))
        })
}

/// Returns the session question that a number entry names by
/// `wait_id` and `title`. `id`, such as `Q2`, names it in the error.
///
/// # Errors
///
/// `HubError::NotDone` when no wait has the ID under the title the
/// user saw, as when the session waits file was removed and its IDs
/// started again at `sq:1`.
fn find_numbered_session_question(
    tools: &Tools<'_>,
    id: &str,
    wait_id: &str,
    title: &str,
) -> Result<SessionWait, HubError> {
    read_session_waits(tools.state_folder)?
        .waits
        .into_iter()
        .find(|wait| wait.id == wait_id && wait.text == title)
        .ok_or_else(|| {
            HubError::NotDone(format!(
                "{id} '{title}' is no longer open as {wait_id}; it may be answered already"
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
pub(crate) fn find_pick_label(lines: &[String]) -> Option<String> {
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
/// left out. It refuses only a missing title, so each caller names a
/// missing part in its own words with `refuse_incomplete_question`.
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
    Ok(question)
}

/// Refuses `question`, a title and its lines, when `find_problems`
/// names a part it lacks. The refusal starts with `opening`, then
/// names each missing part, as in
/// `question 'Deploy?': no Recommended: line`.
fn refuse_incomplete_question(question: &[String], opening: &str) -> Result<(), HubError> {
    let problems = find_problems(&question[1..]);
    if problems.is_empty() {
        return Ok(());
    }
    Err(HubError::NotDone(format!(
        "{opening}: {}",
        problems.join(", ")
    )))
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

/// Returns `lines` as one card entry, with `state_line`, such as
/// `Pick: A` or `Held: merge`, right under the title. Each line after
/// the first starts with two spaces, so `card` keeps the whole
/// question as one entry.
fn format_entry(lines: &[String], state_line: Option<&str>) -> String {
    let mut item = lines.to_vec();
    if let Some(state_line) = state_line {
        item.insert(1, state_line.to_owned());
    }
    item.join("\n  ")
}
