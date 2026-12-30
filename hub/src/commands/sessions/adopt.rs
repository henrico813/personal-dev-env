//! Reads the flags of `hub adopt`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::sessions::handing_off;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct AdoptArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The older hub's or worker's agent name
    pub name: AgentName,
}

pub fn run(args: &AdoptArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    handing_off::run_adopt(&invocation.tools, &run, &args.name, &invocation.now)
}
