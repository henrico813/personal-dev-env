//! Reads the flags of `hub clean`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::sessions::closing;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct CleanArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// Print what it would do, and change nothing
    #[arg(long)]
    pub dry_run: bool,
    /// Clean each run whose hub is open
    #[arg(long, conflicts_with = "run")]
    pub open_runs: bool,
}

pub fn run(args: &CleanArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    if args.open_runs {
        closing::run_clean_open_runs(&invocation.tools, args.dry_run, &invocation.now)
    } else {
        let run = invocation.find_run(&args.run)?;
        closing::run_clean(&invocation.tools, &run, args.dry_run, &invocation.now)
    }
}
