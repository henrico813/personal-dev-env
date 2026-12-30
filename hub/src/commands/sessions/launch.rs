//! Reads the flags of `hub launch`.

use std::path::PathBuf;

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::sessions::launching::{self, LaunchMode, LaunchRequest};
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct LaunchArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The worker's agent name, such as demo-kb-007-impl
    pub name: AgentName,
    /// The handoff file the worker reads first
    pub handoff: PathBuf,
    /// The worker's OpenCode model and effort
    #[arg(long, required_unless_present = "successor")]
    pub model: Option<String>,
    /// Open in the workspace with this label, made when missing
    #[arg(long, value_name = "LABEL")]
    pub workspace: Option<String>,
    /// Start this session's successor beside it, on its model
    #[arg(long, conflicts_with_all = ["model", "workspace"])]
    pub successor: bool,
}

pub fn run(args: &LaunchArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    // Clap takes either `--model` or `--successor`, never both.
    let mode = match &args.model {
        Some(model) => LaunchMode::Worker {
            model: model.clone(),
            workspace: args.workspace.clone(),
        },
        None => LaunchMode::Successor,
    };
    let request = LaunchRequest {
        name: args.name.clone(),
        handoff: args.handoff.clone(),
        mode,
        cwd: invocation.read_current_folder()?,
    };
    launching::run_launch(&invocation.tools, &run, &request, &invocation.now)
}
