//! Reads the flags of `hub status`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::sessions::status_table;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct StatusArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// Print the same facts as JSON
    #[arg(long)]
    pub json: bool,
}

pub fn run(args: &StatusArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    status_table::run_status(&invocation.tools, &run, args.json, &invocation.now)
}
