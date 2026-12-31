//! Reads the flags of `hub inbox`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::messages::delivery;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct InboxArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// Your agent name
    pub name: AgentName,
}

pub fn run(args: &InboxArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    delivery::run_inbox(&run, &args.name, &invocation.now)
}
