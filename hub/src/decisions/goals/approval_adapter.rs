//! Holds the adapter of `add-goal` and `remove-goal`.
//!
//! `hub approval` runs it when `hub goals add` or `remove` asks the user.
//! Read `prepare_goal_change` first, which checks the change and builds
//! the card the user reads, then `write_approved_goal_change`, which
//! changes the row's `goals` in `hub-projects.toml` after the user's yes.
//! The write keeps the user's comments and layout outside that list,
//! since the user edits that file too. toml_edit may move a comment inside
//! a list written over several lines. Each refusal is a `String`, the text that `request`
//! prints.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use toml_edit::{Array, DocumentMut, Item, TableLike};

use crate::decisions::adapters::{AdapterCall, CARD_WIDTH, RunFailure, cut_preview_rows};
use crate::sessions::starting::{format_table_key, list_project_goals};
use crate::shared::run_folder::{take_file_lock, write_file_whole};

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

/// The request file that `hub goals add` and `remove` hand to `request`.
/// The prepare step saves it again as the payload. `project` is the
/// project's name in `hub-projects.toml`, and `goal` the note's whole
/// path. `ask` is a new token for each ask. `request` finds a saved
/// request by the file's bytes, so the token keeps a new ask from reading
/// the answer of an older ask about the same goal.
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
    let request = check_goal_request(action, &call.input, projects_file)?;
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
    let request =
        check_goal_request(action, &call.payload, projects_file).map_err(fail_unchanged)?;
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

/// Checks a request body against the projects file as it is now. Each
/// `Err` says what is wrong and what to do next.
pub(super) fn check_goal_request(
    action: GoalAction,
    body: &Value,
    projects_file: &Path,
) -> Result<GoalRequest, String> {
    let request: GoalRequest = serde_json::from_value(body.clone()).map_err(|_| {
        "the request is not one JSON object with project, goal and ask. Run hub goals \
         add or remove, which writes the request."
            .to_owned()
    })?;
    let goals = find_project_goals(projects_file, &request.project)?;
    check_goal_fits(action, &request.project, &request.goal, &goals)?;
    Ok(request)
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
/// `goals`. Only that list changes, so comments and layout outside it
/// stay. A row
/// left with no goal loses its `goals` line.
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
fn add_goal_to_row(row: &mut dyn TableLike, goal: &str) -> Result<(), String> {
    let Some(item) = row.get_mut("goals") else {
        row.insert("goals", toml_edit::value(Array::from_iter([goal])));
        return Ok(());
    };
    let goals = item
        .as_array_mut()
        .ok_or_else(|| "the row's goals is not a list".to_owned())?;
    goals.push(goal);
    Ok(())
}

/// Takes `goal` out of the row's `goals`, and drops the line when the list
/// is left empty.
fn remove_goal_from_row(row: &mut dyn TableLike, goal: &str) -> Result<(), String> {
    let goals = row
        .get_mut("goals")
        .and_then(Item::as_array_mut)
        .ok_or_else(|| "the row's goals is not a list".to_owned())?;
    goals.retain(|listed| listed.as_str() != Some(goal));
    if goals.is_empty() {
        row.remove("goals");
    }
    Ok(())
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
