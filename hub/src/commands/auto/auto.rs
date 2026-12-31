//! Reads the flags of `hub auto`.

use std::path::{Path, PathBuf};

use crate::auto;
use crate::commands::cli::AutoRunArg;
use crate::commands::invocation::Invocation;
use crate::shared::run_folder::RunFolder;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct AutoArgs {
    #[command(subcommand)]
    pub step: AutoStep,
}

// The steps run in the order the `auto-run` skill gives.
#[derive(clap::Subcommand)]
pub enum AutoStep {
    /// Write the todo cards to todo.md
    ///
    /// Writes each todo card's title, project and criteria to todo.md
    /// in the run folder, and prints it. Run it first, then write
    /// run.md from it.
    #[command(after_help = "Example: hub auto todo --run /tmp/run2")]
    Todo {
        #[command(flatten)]
        run: AutoRunArg,
    },
    /// Compare run.md against the todo cards
    ///
    /// Checks that run.md names every todo card once, and prints how
    /// many cards the run works, or one line per problem. Run it after
    /// each change to run.md.
    #[command(after_help = "Example: hub auto check --run /tmp/run2")]
    Check {
        #[command(flatten)]
        run: AutoRunArg,
    },
    /// Ask the user to approve run.md
    ///
    /// Files the checked run.md as an approval request that shows the
    /// run's cards and tier. The user answers in the Herdr popup, on
    /// the phone or with pde-pr-approve, and a yes saves approved.md.
    /// Exit 3 means no answer yet. After a late yes, hub next in your
    /// hub prints auto run approved. Run it right after the run's
    /// briefing.
    #[command(
        after_help = "Example: hub auto approve \\\n  --run ~/.local/state/herdr-hub.a2 \\\n  --hub-run ~/.local/state/herdr-hub.c1a"
    )]
    Approve {
        #[command(flatten)]
        run: AutoRunArg,
        /// Your own run folder, where hub next prints a later yes
        #[arg(long, value_name = "DIR")]
        hub_run: PathBuf,
    },
    /// Write and print brief-now.md
    ///
    /// Writes brief-now.md, one line per card of the run from its
    /// worker's status file, and prints it. A card waiting on a
    /// question says (needs you). Run it when the user asks for a
    /// status update during the run.
    #[command(after_help = "Example: hub auto now --run /tmp/run2")]
    Now {
        #[command(flatten)]
        run: AutoRunArg,
    },
}

pub fn run(args: &AutoArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let now = &invocation.now;
    match &args.step {
        AutoStep::Todo { run } => auto::run_auto_todo(tools, &invocation.find_auto_run(run)?),
        AutoStep::Check { run } => auto::run_auto_check(tools, &invocation.find_auto_run(run)?),
        // pdev's `request` asks the user and runs `hub approval` after a yes.
        AutoStep::Approve { run, hub_run } => auto::run_auto_approve(
            tools,
            &invocation.find_auto_run(run)?,
            &RunFolder::open(hub_run)?,
            Path::new("request"),
            now,
        ),
        AutoStep::Now { run } => auto::run_auto_now(tools, &invocation.find_auto_run(run)?, now),
    }
}
