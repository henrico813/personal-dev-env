//! Reads the flags of `hub brief`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::decisions::briefing;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct BriefArgs {
    #[command(flatten)]
    pub run: RunArg,
}

pub fn run(args: &BriefArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    briefing::run_brief(&invocation.tools, &run, invocation.now.timestamp())
}
