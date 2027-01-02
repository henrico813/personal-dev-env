//! Holds the adapter of `add-goal` and `remove-goal`.
//!
//! `hub approval` runs it when `hub goals add` or `remove` asks the user.
//! Read `prepare_goal_change` first, which checks the change and builds
//! the card the user reads, then `write_approved_goal_change`, which
//! changes the row's `goals` in `hub-projects.toml` after the user's yes.
//! The user edits that file too, so the write keeps the layout and the
//! comments on other goals and outside the list. Each refusal is a `String`, the text that `request`
//! prints.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use toml_edit::{Array, DocumentMut, Item, TableLike};

use crate::decisions::adapters::{AdapterCall, CARD_WIDTH, RunFailure, cut_preview_rows};
use crate::sessions::starting::{format_table_key, list_project_goals};
use crate::shared::run_folder::{take_file_lock, write_file_whole};

/// The tool `hub goals add` and `remove` file their requests under. Its
/// registry file names `hub approval` as the adapter.
pub(crate) const GOALS_TOOL: &str = "hub-goals";
/// The action `hub goals add` files its request under.
pub(crate) const ADD_GOAL_ACTION: &str = "add-goal";
/// The action `hub goals remove` files its request under.
pub(crate) const REMOVE_GOAL_ACTION: &str = "remove-goal";
/// Starts the line the run step prints after its write, such as
/// `goals of Demo: added DESIGN-Demo`. `hub goals` reads exit 0 as a
/// written change only with this line.
pub(super) const WRITTEN_START: &str = "goals of ";
/// The rows Herdr's popup has left for the preview under the subject.
const PREVIEW_ROWS: usize = 4;

/// Which change a goals request asks for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum GoalAction {
    Add,
    Remove,
}

impl GoalAction {
    /// Returns the action for the name `request` passes, or `None` for
    /// another action.
    pub(super) fn from_name(name: &str) -> Option<GoalAction> {
        match name {
            ADD_GOAL_ACTION => Some(GoalAction::Add),
            REMOVE_GOAL_ACTION => Some(GoalAction::Remove),
            _ => None,
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            GoalAction::Add => ADD_GOAL_ACTION,
            GoalAction::Remove => REMOVE_GOAL_ACTION,
        }
    }
}

/// The request file that `hub goals add` and `remove` hand to
/// `request`, and the payload of the approval call. `project` is the
/// row's name in `hub-projects.toml`, `goal` the note's whole path, and
/// `ask` the token `make_ask_token` makes.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GoalRequest {
    pub(super) project: String,
    pub(super) goal: PathBuf,
    pub(super) ask: String,
}

/// Checks a request and returns the payload and the approval card. It
/// only reads files.
pub(crate) fn prepare_goal_change(
    call: &AdapterCall,
    projects_file: &Path,
) -> Result<Value, String> {
    let action = read_action(call)?;
    let request = read_goal_request(&call.input)?;
    check_goal_in_file(action, &request, projects_file)?;
    let card = build_approval_card(action, &request, projects_file);
    Ok(json!({"payload": request, "card": card}))
}

/// Checks the request again under `.hub-projects.toml.lock` beside the
/// file, so two approved changes never write over each other. Then writes
/// the change to the row's `goals` and returns the line the run step
/// prints. Every failure leaves the file as it was, so each is
/// `unchanged`.
pub(crate) fn write_approved_goal_change(
    call: &AdapterCall,
    projects_file: &Path,
) -> Result<String, RunFailure> {
    let fail_unchanged = |reason: String| RunFailure {
        reason,
        unchanged: true,
    };
    let action = read_action(call).map_err(fail_unchanged)?;
    let lock_path = projects_file.with_file_name(".hub-projects.toml.lock");
    let _lock = take_file_lock(&lock_path).map_err(|error| fail_unchanged(error.to_string()))?;
    let request = read_goal_request(&call.payload).map_err(fail_unchanged)?;
    check_goal_in_file(action, &request, projects_file).map_err(fail_unchanged)?;
    let text = fs::read_to_string(projects_file).map_err(|error| {
        fail_unchanged(format!("cannot read {}: {error}", projects_file.display()))
    })?;
    let changed = change_goal_in_text(&text, action, &request).map_err(fail_unchanged)?;
    write_file_whole(projects_file, &changed).map_err(|error| fail_unchanged(error.to_string()))?;
    let verb = match action {
        GoalAction::Add => "added",
        GoalAction::Remove => "removed",
    };
    Ok(format!(
        "{WRITTEN_START}{}: {verb} {}",
        request.project,
        name_goal(&request.goal)
    ))
}

/// Reads a request body, or returns the refusal for one that is not a
/// goals request.
fn read_goal_request(body: &Value) -> Result<GoalRequest, String> {
    serde_json::from_value(body.clone()).map_err(|_| {
        "the request is not one JSON object with project, goal and ask. Run hub goals \
         add or remove, which writes the request."
            .to_owned()
    })
}

/// Checks a request against the projects file as it is now. Each `Err`
/// says what is wrong and what to do next.
pub(super) fn check_goal_in_file(
    action: GoalAction,
    request: &GoalRequest,
    projects_file: &Path,
) -> Result<(), String> {
    let goals = find_project_goals(projects_file, &request.project)?;
    check_goal_fits(action, &request.project, &request.goal, &goals)
}

/// Returns the goals of `project` in the projects file.
pub(super) fn find_project_goals(
    projects_file: &Path,
    project: &str,
) -> Result<Vec<PathBuf>, String> {
    let rows = list_project_goals(projects_file)
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    let row = rows.into_iter().find(|row| row.name == project);
    row.map(|row| row.goals).ok_or_else(|| {
        format!(
            "{} has no project {project}. Run hub goals to read the names.",
            projects_file.display()
        )
    })
}

/// Checks that `goal` can be added to or removed from `goals`.
fn check_goal_fits(
    action: GoalAction,
    project: &str,
    goal: &Path,
    goals: &[PathBuf],
) -> Result<(), String> {
    let is_listed = goals.iter().any(|listed| listed == goal);
    let shown = goal.display();
    match action {
        GoalAction::Add if !goal.is_absolute() => Err(format!(
            "{shown} is not a whole path. Give the goal note's whole path, such as \
             /home/me/notes/DESIGN-Demo.md."
        )),
        GoalAction::Add if !goal.is_file() => Err(format!(
            "{shown} is not a file. hub groom reads each goal whole, so a goal must be a \
             note that exists."
        )),
        GoalAction::Add if is_listed => Err(format!(
            "{project} already lists {shown} as a goal, so there is nothing to add. Run \
             hub goals to read its goals."
        )),
        GoalAction::Remove if !is_listed => Err(format!(
            "{project} no longer lists {shown} as a goal. Run hub goals to read its goals."
        )),
        _ => Ok(()),
    }
}

/// Returns the goal's note name, its file name without the extension.
pub(super) fn name_goal(goal: &Path) -> String {
    let stem = goal.file_stem().unwrap_or(goal.as_os_str());
    stem.to_string_lossy().into_owned()
}

/// Returns the action of a call, or the refusal for one this adapter does
/// not handle.
fn read_action(call: &AdapterCall) -> Result<GoalAction, String> {
    GoalAction::from_name(&call.action)
        .ok_or_else(|| format!("{} is no action of hub goals", call.action))
}

/// Returns `text` with the goal added to or taken out of the row's
/// `goals`. A row left with no goal loses its `goals` line.
fn change_goal_in_text(
    text: &str,
    action: GoalAction,
    request: &GoalRequest,
) -> Result<String, String> {
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error| format!("hub-projects.toml does not parse: {error}"))?;
    let project = &request.project;
    let row = document
        .get_mut("project")
        .and_then(Item::as_table_like_mut)
        .and_then(|projects| projects.get_mut(project))
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| format!("hub-projects.toml has no project {project}"))?;
    let goal = request.goal.to_string_lossy();
    match action {
        GoalAction::Add => add_goal_to_row(row, &goal)?,
        GoalAction::Remove => remove_goal_from_row(row, &goal)?,
    }
    Ok(document.to_string())
}

/// Appends `goal` to the row's `goals`, making the list when it is missing.
/// In a list written one goal per line, the new goal gets its own line.
fn add_goal_to_row(row: &mut dyn TableLike, goal: &str) -> Result<(), String> {
    let Some(item) = row.get_mut("goals") else {
        row.insert("goals", toml_edit::value(Array::from_iter([goal])));
        return Ok(());
    };
    let goals = item
        .as_array_mut()
        .ok_or_else(|| "the row's goals is not a list".to_owned())?;
    move_last_comment_to_trailing(goals);
    let Some((last_line_end, after)) = split_first_line(&read_raw_text(goals.trailing())) else {
        goals.push(goal);
        return Ok(());
    };
    let last_prefix = goals.iter().last().map_or(String::new(), read_prefix_text);
    let indent = last_prefix.rsplit('\n').next().unwrap_or_default();
    let mut value = toml_edit::Value::from(goal);
    value
        .decor_mut()
        .set_prefix(format!("{last_line_end}\n{indent}"));
    goals.push_formatted(value);
    goals.set_trailing(format!("\n{after}"));
    Ok(())
}

/// Takes `goal` out of the row's `goals`, and drops the line when the list
/// is left empty. In a list written one goal per line, the comment at the
/// end of the goal's line goes with it, and every other comment stays on
/// its own goal.
fn remove_goal_from_row(row: &mut dyn TableLike, goal: &str) -> Result<(), String> {
    let goals = row
        .get_mut("goals")
        .and_then(Item::as_array_mut)
        .ok_or_else(|| "the row's goals is not a list".to_owned())?;
    move_last_comment_to_trailing(goals);
    let found = goals
        .iter()
        .position(|listed| listed.as_str() == Some(goal));
    let Some(index) = found else {
        return Ok(());
    };
    let removed = goals.remove(index);
    // The removed goal's prefix ends the line of the goal before it, and
    // the start of the next prefix, or of `trailing`, ends the removed
    // goal's own line.
    let removed_prefix = read_prefix_text(&removed);
    let line_before = removed_prefix
        .rsplit_once('\n')
        .map(|(start, _)| format!("{start}\n"));
    let next_text = match goals.get(index) {
        Some(next) => read_prefix_text(next),
        None => read_raw_text(goals.trailing()),
    };
    let joined = match (line_before, split_first_line(&next_text)) {
        (Some(line_before), Some((_, after))) => format!("{line_before}{after}"),
        // On one line, the first goal left takes the removed goal's space.
        _ if index == 0 => removed_prefix,
        _ => next_text,
    };
    match goals.get_mut(index) {
        Some(next) => next.decor_mut().set_prefix(joined),
        None => goals.set_trailing(joined),
    }
    if goals.is_empty() {
        row.remove("goals");
    }
    Ok(())
}

/// Puts a comma after the last goal of a list written over several lines
/// with no trailing comma, and moves the text after that goal into the
/// list's `trailing`. Then the end of the last goal's line is always at
/// the start of `trailing`.
fn move_last_comment_to_trailing(goals: &mut Array) {
    if goals.trailing_comma() {
        return;
    }
    let Some(last) = goals.iter_mut().last() else {
        return;
    };
    let suffix = last.decor().suffix().map_or(String::new(), read_raw_text);
    if !suffix.contains('\n') {
        return;
    }
    last.decor_mut().set_suffix("");
    let trailing = read_raw_text(goals.trailing());
    goals.set_trailing(format!("{suffix}{trailing}"));
    goals.set_trailing_comma(true);
}

/// Splits `text` at its first newline, or returns `None` for text with
/// none, as in a list written on one line.
fn split_first_line(text: &str) -> Option<(String, String)> {
    let (line_end, after) = text.split_once('\n')?;
    Some((line_end.to_owned(), after.to_owned()))
}

/// Returns the text before a goal in its list, such as a newline, the
/// indent and any comment that ends the line before.
fn read_prefix_text(value: &toml_edit::Value) -> String {
    value.decor().prefix().map_or(String::new(), read_raw_text)
}

/// Returns the text of whitespace and comments that toml_edit kept from
/// the file.
fn read_raw_text(raw: &toml_edit::RawString) -> String {
    raw.as_str().unwrap_or_default().to_owned()
}

/// Builds the approval card. The phone question shows the subject, so it
/// names the note. The preview shows the path in rows of `CARD_WIDTH`,
/// at most `PREVIEW_ROWS`, and the full text holds the whole path.
fn build_approval_card(action: GoalAction, request: &GoalRequest, projects_file: &Path) -> Value {
    let (label, mark) = match action {
        GoalAction::Add => ("add goal", "+"),
        GoalAction::Remove => ("remove goal", "-"),
    };
    let path = request.goal.to_string_lossy();
    let letters: Vec<char> = path.chars().collect();
    let rows = letters
        .chunks(CARD_WIDTH)
        .map(|chunk| chunk.iter().collect())
        .collect();
    let preview_rows = cut_preview_rows(rows, PREVIEW_ROWS, "rows");
    json!({
        "tool": "Hub",
        "action": label,
        "target": request.project,
        "where": "hub-projects.toml",
        "subject": name_goal(&request.goal),
        "preview": {"text": preview_rows.join("\n")},
        "full": format!(
            "goals of [project.{}] in {}\n{mark}{path}\n\nhub groom judges the project's \
             draft cards against its goals.",
            format_table_key(&request.project),
            projects_file.display()
        ),
        "risk": "normal",
        "phone": "ask",
    })
}
