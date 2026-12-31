//! Runs `hub approval` for each of hub's two approval tools.
//!
//! pdev's `request` starts it as the adapter of `hub-rules` and of
//! `hub-auto-run`. Read `run_approval_adapter` first. It reads one call,
//! picks the tool's adapter and wraps what the adapter returns as the
//! reply. `rules::approval_adapter` holds the adapter of `hub-rules`, and
//! `auto::approval_adapter` the adapter of `hub-auto-run`. The commands
//! that file a request read its ID with `find_request_id`.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use jiff::Zoned;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::rules::{self, RULES_TOOL};
use crate::auto::approval_adapter::{self as auto_adapter, AUTO_RUN_TOOL};
use crate::shared::HubError;
use crate::shared::Outcome;

/// The widest row a card may hold. Herdr's popup shows 37 columns of a row
/// and cuts the rest with no mark.
pub(crate) const CARD_WIDTH: usize = 37;

/// The version of the adapter protocol hub speaks. pdev sends it in each
/// call and reads it in each reply.
const PROTOCOL: u32 = 1;
/// The tool of a call that names none.
const UNNAMED_TOOL: &str = "";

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
    /// Picks the adapter. pdev sends the name it found this program by,
    /// and a call that names none goes to the rules adapter.
    #[serde(default)]
    tool: String,
    pub(crate) action: String,
    /// The folder `request` ran in, which must be a hub's run folder.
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

/// The adapters of `hub approval`, one for each of hub's tools.
#[derive(Clone, Copy)]
enum Adapter {
    Rules,
    AutoRun,
}

/// Answers one JSON call from `request` with one JSON line, where a refusal
/// or a failed run step is an `Ok` reply. `runs_folder` is the folder hubs
/// make their run folders in, and a change to a folder that is not right
/// inside it is refused. `now` is the time an approved auto run records.
///
/// # Errors
/// Returns an error only when the call does not parse, its protocol is not
/// `PROTOCOL` or it names a tool with no adapter here. After such an error
/// `request` cannot tell whether the run step wrote.
pub fn run_approval_adapter(
    step: AdapterStep,
    call_text: &str,
    runs_folder: &Path,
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
    let adapter = match call.tool.as_str() {
        AUTO_RUN_TOOL => Adapter::AutoRun,
        RULES_TOOL | UNNAMED_TOOL => Adapter::Rules,
        other => {
            return Err(HubError::Usage(format!(
                "hub approval has no adapter for the tool {other}"
            )));
        }
    };
    let mut reply = match step {
        AdapterStep::Prepare => {
            let prepared = match adapter {
                Adapter::AutoRun => auto_adapter::prepare_run_request(&call, runs_folder),
                Adapter::Rules => rules::prepare_rule_change(&call, call_text, runs_folder),
            };
            prepared.unwrap_or_else(|reason| json!({"refused": reason}))
        }
        AdapterStep::Run => {
            let written = match adapter {
                Adapter::AutoRun => auto_adapter::write_approved_run(&call, runs_folder, now),
                Adapter::Rules => rules::write_approved_change(&call, call_text, runs_folder),
            };
            match written {
                Ok(output) => json!({"exit": 0, "output": output, "unchanged": false}),
                Err(failure) => json!({
                    "exit": 1,
                    "output": failure.reason,
                    "unchanged": failure.unchanged,
                }),
            }
        }
    };
    reply["protocol"] = Value::from(PROTOCOL);
    Ok(Outcome::from_line(reply.to_string()))
}

/// Returns the ID of the request that the approval program named on its
/// standard error, which is the SHA-256 that pdev names the request by.
pub(crate) fn find_request_id(stderr: &str) -> Option<String> {
    REQUEST_ID
        .find(stderr)
        .map(|found| found.as_str().to_owned())
}
