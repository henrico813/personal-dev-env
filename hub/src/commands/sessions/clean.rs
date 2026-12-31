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
    ///
    /// Cleans each run whose hub this machine's Herdr lists now, as
    /// that hub would from its own pane, and leaves the runs of hubs
    /// that ended. When two run folders name the same hub, the one
    /// that named it last is that hub's run. An auto run is left
    /// alone until its auto hub writes its end brief. A run that
    /// fails does not stop the others.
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
