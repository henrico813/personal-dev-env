//! Reads the flags of `hub park`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::sessions::closing;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct ParkArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The session's agent name
    pub name: AgentName,
}

pub fn run(args: &ParkArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    closing::run_park(&invocation.tools, &run, &args.name, &invocation.now)
}
