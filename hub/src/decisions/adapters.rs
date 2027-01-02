//! Runs `hub approval`, the adapter of hub's approval tools.
//!
//! pdev's `request` starts it for a change to `rules.md`, the start of an
//! auto run and a change to a project's goals. Read `run_approval_adapter`
//! first. It reads one call, picks the adapter by the call's action and
//! wraps what the adapter returns as the reply. `auto::approval_adapter`
//! holds the adapter of the action `start-auto-run`,
//! `goals::approval_adapter` that of `add-goal` and `remove-goal`, and
//! `rules::approval_adapter` the adapter of every other action. The commands
//! that file a request start `request` with `run_request_program`, and
//! share the words they print about its answer.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use jiff::Zoned;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::goals::{self, ADD_GOAL_ACTION, REMOVE_GOAL_ACTION};
use super::rules;
use crate::auto::approval_adapter::{self as auto_adapter, START_ACTION};
use crate::shared::HubError;
use crate::shared::Outcome;
use AdapterStep::{Prepare, Run};

/// The widest row a card may hold. Herdr's popup shows 37 columns of a row
/// and cuts the rest with no mark.
pub(crate) const CARD_WIDTH: usize = 37;

/// The version of the adapter protocol hub speaks. pdev sends it in each
/// call and reads it in each reply.
const PROTOCOL: u32 = 1;
/// The path `request` reads its own standard input by, in place of a file.
const STANDARD_INPUT: &str = "/dev/stdin";

/// A request's ID as pdev prints it, the 64 hex digits of a SHA-256.
static REQUEST_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[0-9a-f]{64}\b").unwrap());

/// Which step of an approval `request` wants. The prepare step comes
/// before it asks the user, and the run step after the user's yes.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum AdapterStep {
    Prepare,
    Run,
}

/// One call from `request`, as JSON on standard input.
#[derive(Deserialize)]
pub(crate) struct AdapterCall {
    protocol: u32,
    /// Picks the adapter, such as `add-rules` or `start-auto-run`.
    pub(crate) action: String,
    /// The folder `request` ran in. A rules change must run in a hub's run
    /// folder.
    pub(crate) directory: PathBuf,
    /// The ID pdev saved the request under.
    #[serde(default)]
    pub(crate) request_id: String,
    /// The JSON of the request file, sent to the prepare step.
    #[serde(default)]
    pub(crate) input: Value,
    /// What the prepare step returned for the request, sent to the run
    /// step.
    #[serde(default)]
    pub(crate) payload: Value,
}

/// A failed run step.
pub(crate) struct RunFailure {
    /// Why the step failed, sent as the reply's `output`. `request`
    /// prints it to the agent on exit 5.
    pub(crate) reason: String,
    /// True when the step wrote no file, so `request` exits 5 and not 6.
    pub(crate) unchanged: bool,
}

/// What the approval program left when it ended.
pub(crate) struct ProgramResult {
    /// `None` when a signal stopped the program.
    pub(crate) code: Option<i32>,
    /// After a yes, holds the line that `hub approval run` printed.
    pub(crate) stdout: String,
    /// Worded for a caller that ran the program by hand.
    pub(crate) stderr: String,
}

/// Answers one JSON call from `request` with one JSON line, where a refusal
/// or a failed run step is an `Ok` reply. `runs_folder` is the folder hubs
/// make their run folders in, and a change to a folder that is not right
/// inside it is refused. `projects_file` is `hub-projects.toml`, whose
/// goals the goals actions change. `now` is the time an approved auto run
/// records.
///
/// # Errors
/// Returns an error only when the call does not parse, its protocol is not
/// `PROTOCOL`. After such an error
/// `request` cannot tell whether the run step wrote.
pub fn run_approval_adapter(
    step: AdapterStep,
    call_text: &str,
    runs_folder: &Path,
    projects_file: &Path,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let call: AdapterCall = serde_json::from_str(call_text)
        .map_err(|error| HubError::Usage(format!("not an adapter call, {error}")))?;
    if call.protocol != PROTOCOL {
        return Err(HubError::Usage(format!(
            "adapter protocol {} is not {PROTOCOL}",
            call.protocol
        )));
    }
    // The rules adapter refuses an action it does not know.
    let mut reply = match (call.action.as_str(), step) {
        (START_ACTION, Prepare) => {
            reply_to_prepare(auto_adapter::prepare_run_request(&call, runs_folder))
        }
        (START_ACTION, Run) => {
            reply_to_run(auto_adapter::write_approved_run(&call, runs_folder, now))
        }
        (ADD_GOAL_ACTION | REMOVE_GOAL_ACTION, Prepare) => {
            reply_to_prepare(goals::prepare_goal_change(&call, projects_file))
        }
        (ADD_GOAL_ACTION | REMOVE_GOAL_ACTION, Run) => {
            reply_to_run(goals::write_approved_goal_change(&call, projects_file))
        }
        (_, Prepare) => reply_to_prepare(rules::prepare_rule_change(&call, call_text, runs_folder)),
        (_, Run) => reply_to_run(rules::write_approved_change(&call, call_text, runs_folder)),
    };
    reply["protocol"] = Value::from(PROTOCOL);
    Ok(Outcome::from_line(reply.to_string()))
}

/// Returns the ID of the request that the approval program named on its
/// standard error, which is the SHA-256 that pdev names the request by.
fn find_request_id(stderr: &str) -> Option<String> {
    REQUEST_ID
        .find(stderr)
        .map(|found| found.as_str().to_owned())
}

/// Returns the reply to a prepare step, where a refusal is an `Ok` reply.
fn reply_to_prepare(prepared: Result<Value, String>) -> Value {
    prepared.unwrap_or_else(|reason| json!({"refused": reason}))
}

/// Returns the reply to a run step, where a failed write is an `Ok` reply.
fn reply_to_run(written: Result<String, RunFailure>) -> Value {
    match written {
        Ok(output) => json!({"exit": 0, "output": output, "unchanged": false}),
        Err(failure) => json!({
            "exit": 1,
            "output": failure.reason,
            "unchanged": failure.unchanged,
        }),
    }
}

/// Runs `request ARGS /dev/stdin` in `folder` and writes `filed` to its
/// standard input. `request` reads that path as its file, and takes the
/// folder it runs in as the request's folder. It finds an earlier request
/// by the tool, the action, these bytes and that folder.
///
/// # Errors
/// Returns `HubError::Exited` with code 1 when the program cannot start.
pub(crate) fn run_request_program(
    program: &Path,
    args: &[&str],
    folder: &Path,
    filed: &str,
) -> Result<ProgramResult, HubError> {
    let started = Command::new(program)
        .args(args)
        .arg(STANDARD_INPUT)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let output = started.and_then(|mut child| {
        // A program that ends without reading fails this write, and its exit
        // code then says what happened.
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(filed.as_bytes());
        }
        child.wait_with_output()
    });
    let output = output.map_err(|source| {
        let is_missing = source.kind() == io::ErrorKind::NotFound;
        let what = if is_missing {
            "the approval program is not installed".to_owned()
        } else {
            format!("the approval program cannot start ({})", source.kind())
        };
        HubError::Exited {
            code: 1,
            next_step: format!(
                "{what}; ask the user to run pde-installer install. Then run this same \
                 command again."
            ),
        }
    })?;
    Ok(ProgramResult {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Says what the agent does while the user has not answered, from the
/// `stderr` of `request`. Hub cannot tell whether a popup or a phone
/// question reached the user, so it always passes on the command the user
/// answers with in a terminal. `what_waits` names what waits when
/// `request` printed no ID, such as `a change to the hub's rules`.
pub(crate) fn describe_wait(stderr: &str, what_waits: &str) -> String {
    let wait = "the user has not answered yet. Nothing changes until the user says yes. \
                Run this same command again later to read the answer. If no popup or \
                phone question reached the user,";
    match find_request_id(stderr) {
        Some(id) => format!(
            "{wait} tell them to answer in a terminal with pde-pr-approve {id}. Never \
             run that command yourself, since only the user answers."
        ),
        None => format!("{wait} tell them that {what_waits} waits for an answer."),
    }
}

/// Returns what `request` printed on `stderr` as one line, without the
/// `request: ` that starts each of its lines.
pub(crate) fn join_program_lines(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(|line| line.strip_prefix("request: ").unwrap_or(line).trim())
        .filter(|line| !line.is_empty())
        .collect();
    lines.join(" ")
}

/// Keeps the first `limit` rows of a card's preview. When more do not fit,
/// the last row kept counts the rows left out, such as
/// `(2 more cards; v shows all)`, so none is hidden without a mark.
pub(crate) fn cut_preview_rows(mut rows: Vec<String>, limit: usize, noun: &str) -> Vec<String> {
    if rows.len() > limit {
        let left_out = rows.len() - (limit - 1);
        rows.truncate(limit - 1);
        rows.push(format!("({left_out} more {noun}; v shows all)"));
    }
    rows
}
