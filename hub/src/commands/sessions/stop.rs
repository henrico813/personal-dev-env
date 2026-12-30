//! Reads the flags of `hub stop`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::sessions::closing;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct StopArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The worker's agent name
    pub name: AgentName,
    /// Stop the worker even in its turn
    #[arg(long)]
    pub force: bool,
}

pub fn run(args: &StopArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    closing::run_stop(&invocation.tools, &run, &args.name, args.force)
}
