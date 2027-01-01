//! Does the work of `hub goals`, `hub goals add` and `remove`.
//!
//! A goal is a design doc or roadmap in the `goals` list of a project's
//! row of `hub-projects.toml`. `hub groom` judges the project's draft
//! cards against its goals, and `hub start` lists them in each handoff.
//! `run_goals` lists them. `run_goal_change` asks the user before a goal
//! changes, as `hub rules add` does, and the `approval_adapter` module
//! writes the change after the user's yes.

mod approval_adapter;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use jiff::Zoned;

use self::approval_adapter::{
    GoalAction, GoalRequest, WRITTEN_START, check_goal_request, find_project_goals, name_goal,
};
use crate::decisions::adapters::{describe_wait, join_program_lines};
use crate::decisions::approval_asks::{
    AskFiles, StoredAsk, find_or_store_ask, forget_waiting_ask, make_ask_token,
    make_damaged_file_error, send_ask_to_program,
};
use crate::decisions::rules::RULES_TOOL;
use crate::sessions::starting::list_project_goals;
use crate::shared::{HubError, Outcome, Tools};
pub(crate) use approval_adapter::{
    ADD_GOAL_ACTION, REMOVE_GOAL_ACTION, prepare_goal_change, write_approved_goal_change,
};

/// Holds each `add` and `remove` ask whose last answer has not been read,
/// in the state folder.
const WAITING_FILE: &str = "goals-waiting.json";
/// Guards `WAITING_FILE`.
const WAITING_LOCK: &str = "goals-waiting.json.lock";

/// One command that asks the user to change a project's goals.
pub enum GoalChange {
    Add {
        project: String,
        /// The goal note's whole path.
        goal: PathBuf,
    },
    /// Takes out goal `number` of the project, as `hub goals` numbers it.
    Remove { project: String, number: usize },
}

impl GoalChange {
    /// Returns the command's words after `hub goals`, such as
    /// `remove Demo 2`. A rerun finds its earlier ask by them.
    fn to_command_words(&self) -> String {
        match self {
            GoalChange::Add { project, goal } => format!("add {project} {}", goal.display()),
            GoalChange::Remove { project, number } => format!("remove {project} {number}"),
        }
    }

    fn to_action(&self) -> GoalAction {
        match self {
            GoalChange::Add { .. } => GoalAction::Add,
            GoalChange::Remove { .. } => GoalAction::Remove,
        }
    }
}

/// Lists each project of the projects file in name order, with its goals
/// numbered under it, and names each project with none, such as
/// `Homelab: no goals`.
///
/// # Errors
/// `HubError::File` for a projects file that cannot be read or does not
/// parse.
pub fn run_goals(tools: &Tools<'_>) -> Result<Outcome, HubError> {
    let file = tools.projects_file;
    let Some(rows) = list_project_goals(file)? else {
        return Ok(Outcome::from_line(format!(
            "no projects file at {}",
            file.display()
        )));
    };
    if rows.is_empty() {
        return Ok(Outcome::from_line(format!(
            "{} lists no project",
            file.display()
        )));
    }
    let mut lines = Vec::new();
    for row in rows {
        let (project, goals) = (row.name, row.goals);
        let count = match goals.len() {
            0 => "no goals".to_owned(),
            1 => "1 goal".to_owned(),
            count => format!("{count} goals"),
        };
        lines.push(format!("{project}: {count}"));
        let numbered = goals.iter().zip(1..);
        lines.extend(numbered.map(|(goal, number)| format!("  {number} {}", name_goal(goal))));
    }
    Ok(Outcome { lines })
}

/// Asks the user to add or remove a goal, and prints the answer. The goal
/// changes only when the user says yes, and `hub approval` writes it.
/// `program` is pdev's `request`, which runs in the state folder, made
/// here when missing. Prints which goal it asks about before the answer,
/// which may take 90 seconds.
///
/// Keeps each ask in `goals-waiting.json` in the state folder until its
/// last answer is read. Until then, the same command from the same agent
/// reads that answer, and `remove` does not look N up again.
///
/// # Errors
/// `HubError::Usage`, and asks the user nothing, for a project or number
/// the projects file lacks, a change the approval step would refuse, and
/// `--retry` with no ask to retry. `HubError::Exited` with the next step
/// when the answer is not a yes that was written.
pub fn run_goal_change(
    tools: &Tools<'_>,
    change: &GoalChange,
    retry: bool,
    program: &Path,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let folder = tools.state_folder;
    fs::create_dir_all(folder).map_err(|source| HubError::File {
        path: folder.to_owned(),
        source,
    })?;
    let files = AskFiles {
        folder,
        waiting: WAITING_FILE,
        lock: WAITING_LOCK,
        folder_name: "~/.local/state/pde",
        list_command: "hub goals",
    };
    let make_new = || make_new_ask(tools.projects_file, change, retry);
    let stored = find_or_store_ask(tools, &files, change.to_command_words(), now, make_new)?;
    let entry = stored.as_waiting_ask();
    let request: GoalRequest =
        serde_json::from_str(&entry.filed_text).map_err(|_| make_damaged_file_error(&files))?;
    // This line comes before the answer, which may take 90 seconds.
    let asked_about = describe_asked_goal(change, &stored, &request);
    let mut stdout = io::stdout();
    let _ = writeln!(stdout, "{asked_about}");
    let _ = stdout.flush();
    let tool_and_action = [RULES_TOOL, change.to_action().as_str()];
    let result = send_ask_to_program(program, retry, folder, tool_and_action, &entry.filed_text)?;
    let exit_with = |code, next_step: String| Err(HubError::Exited { code, next_step });
    // An ask is forgotten once its last answer is read. After that, the same
    // words are a new ask.
    let (answer, is_last_answer) = match result.code {
        Some(0) if result.stdout.starts_with(WRITTEN_START) => {
            let lines = result.stdout.lines().map(str::to_owned).collect();
            (Ok(Outcome { lines }), true)
        }
        Some(0) => (
            exit_with(
                1,
                "the approval program ended without the result of the change, so nothing \
                 says that a goal changed. Run hub goals to read the goals as they are now, \
                 and ask the user to run pde-installer install."
                    .to_owned(),
            ),
            false,
        ),
        Some(2) => {
            let said = join_program_lines(&result.stderr);
            let reason = said
                .rsplit_once("refused: ")
                .map_or(said.as_str(), |(_, r)| r);
            (
                exit_with(2, format!("the user was not asked, since {reason}")),
                true,
            )
        }
        Some(3) => {
            let next_step = describe_wait(&result.stderr, "a change to the project's goals");
            (exit_with(3, next_step), false)
        }
        Some(4) => (
            exit_with(
                4,
                "the user said no, so no goal changed. Run the command again only when \
                 the user asks for the change."
                    .to_owned(),
            ),
            true,
        ),
        // The ask stays, so `--retry` finds it.
        Some(5) => (
            exit_with(
                5,
                format!(
                    "the user said yes, but the write failed and changed no file. Run hub \
                     goals to read the goals as they are now. To ask again, run this \
                     command with --retry.{}",
                    quote_reason(&result.stdout)
                ),
            ),
            false,
        ),
        Some(6) => (
            exit_with(
                6,
                "the write was cut off, so hub-projects.toml may have changed. Ask the \
                 user to check its goals by hand, then run hub goals."
                    .to_owned(),
            ),
            true,
        ),
        // Any other code names no answer, so it comes out as a failed program.
        Some(code) => (
            exit_with(
                1,
                format!(
                    "the approval program failed with exit {code}, and no goal changed. Ask \
                     the user to run pde-installer install. Then run this same command \
                     again.{}",
                    quote_reason(&result.stderr)
                ),
            ),
            false,
        ),
        None => (
            exit_with(
                1,
                "the approval program was stopped before it answered, so hub cannot tell \
                 whether the user was asked. Run this same command again to read the \
                 answer."
                    .to_owned(),
            ),
            false,
        ),
    };
    let forgotten = if is_last_answer {
        forget_waiting_ask(&files, entry)
    } else {
        Ok(())
    };
    // The answer matters more than a failed write of the waiting file, which
    // only makes a rerun read the same answer again.
    let outcome = answer?;
    forgotten.map(|()| outcome)
}

/// Builds and checks a new ask, with a new token, and returns the text to
/// file. A number is looked up in the goals as `hub goals` numbers them
/// now. `--retry` makes no new ask, since it only asks again.
fn make_new_ask(
    projects_file: &Path,
    change: &GoalChange,
    retry: bool,
) -> Result<(String, ()), HubError> {
    if retry {
        return Err(HubError::Usage(
            "--retry found no earlier question of this command to ask again; it works \
             only after exit 5. Run the command without --retry."
                .to_owned(),
        ));
    }
    let (project, goal) = match change {
        GoalChange::Add { goal, .. } if goal.to_str().is_none() => {
            return Err(HubError::Usage(format!(
                "{} is not UTF-8 text. Rename the note so its path is UTF-8, then run \
                 this command again.",
                goal.display()
            )));
        }
        GoalChange::Add { project, goal } => (project, goal.clone()),
        GoalChange::Remove { project, number } => (
            project,
            find_goal_by_number(projects_file, project, *number)?,
        ),
    };
    let request = GoalRequest {
        project: project.clone(),
        goal,
        ask: make_ask_token(),
    };
    // The check above makes the goal UTF-8, so the request serializes.
    let body = serde_json::to_value(&request).expect("UTF-8 text always serializes");
    check_goal_request(change.to_action(), &body, projects_file).map_err(HubError::Usage)?;
    let filed_text = serde_json::to_string(&request).expect("UTF-8 text always serializes");
    Ok((filed_text, ()))
}

/// Returns goal `number` of `project`, counted from 1 as `hub goals`
/// numbers them.
fn find_goal_by_number(
    projects_file: &Path,
    project: &str,
    number: usize,
) -> Result<PathBuf, HubError> {
    let goals = find_project_goals(projects_file, project).map_err(HubError::Usage)?;
    let found = number.checked_sub(1).and_then(|index| goals.get(index));
    found.cloned().ok_or_else(|| {
        HubError::Usage(format!(
            "{project} has no goal {number}. hub goals lists {} goals of {project}, \
             numbered from 1. Run hub goals to read the numbers.",
            goals.len()
        ))
    })
}

/// Says which goal the ask is about, before its answer is read. An earlier
/// ask names its goal by the note, since the number may name another goal
/// by now.
fn describe_asked_goal<T>(
    change: &GoalChange,
    stored: &StoredAsk<T>,
    request: &GoalRequest,
) -> String {
    let name = name_goal(&request.goal);
    match (change, stored) {
        (_, StoredAsk::Earlier(_)) => {
            format!("this is the answer to your earlier question about the goal {name}")
        }
        (GoalChange::Remove { project, number }, StoredAsk::New(..)) => {
            format!("goal {number} of {project} is: {name}")
        }
        (GoalChange::Add { project, .. }, StoredAsk::New(..)) => {
            format!("asking the user to add {name} to the goals of {project}")
        }
    }
}

/// Returns a sentence that passes on what the approval program said, or
/// nothing when it said nothing.
fn quote_reason(said: &str) -> String {
    let reason = join_program_lines(said);
    if reason.is_empty() {
        return String::new();
    }
    format!(" The approval program said: {reason}")
}
