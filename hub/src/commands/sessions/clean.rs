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
    /// Clean the tabs of runs whose hub ended
    ///
    /// Cleans the sessions of each run whose hub ended, which the other
    /// forms leave alone. A session counts when such a run added it,
    /// started it or holds its report, and no run with an open hub
    /// names it. Each one is judged as hub clean judges it, so a session
    /// at work or one that has not reported stays. A run whose log
    /// cannot be read is skipped, and so is an auto run under way. Its
    /// sessions are then judged by the ended run that also names them.
    /// When session-waits.json cannot be read, no tab closes, since it
    /// may hold a wait of any session.
    #[arg(long, conflicts_with_all = ["run", "open_runs"])]
    pub orphans: bool,
}

pub fn run(args: &CleanArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    if args.orphans {
        closing::run_clean_orphans(&invocation.tools, args.dry_run, &invocation.now)
    } else if args.open_runs {
        closing::run_clean_open_runs(&invocation.tools, args.dry_run, &invocation.now)
    } else {
        let run = invocation.find_run(&args.run)?;
        closing::run_clean(&invocation.tools, &run, args.dry_run, &invocation.now)
    }
}
