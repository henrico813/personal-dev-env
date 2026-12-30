//! Reads the flags of `hub send`.

use std::fs;
use std::path::PathBuf;

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::messages::delivery::{self, SendRequest};
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct SendArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The session's agent name
    pub name: AgentName,
    /// The message text
    #[arg(required_unless_present = "file", conflicts_with = "file")]
    pub message: Option<String>,
    /// Read the message from this file
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
}

/// `machine` is the global `--machine` label, which sends the message
/// through that machine's Herdr.
pub fn run(
    args: &SendArgs,
    machine: Option<&str>,
    invocation: &Invocation<'_>,
) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    // clap lets exactly one of MESSAGE and `--file` through.
    let text = match &args.file {
        Some(path) => fs::read_to_string(path).map_err(|source| HubError::File {
            path: path.clone(),
            source,
        })?,
        None => args.message.clone().unwrap_or_default(),
    };
    let request = SendRequest {
        name: args.name.clone(),
        machine: machine.map(str::to_owned),
        text,
    };
    delivery::run_send(&invocation.tools, &run, &request, &invocation.now)
}
