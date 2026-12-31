//! Reads the flags of `hub week`.

use std::path::Path;

use crate::commands::invocation::Invocation;
use crate::history::week_counts;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct WeekArgs {
    /// Also send the lines to the phone with moshi-hook
    #[arg(long)]
    pub send: bool,
}

pub fn run(args: &WeekArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let notifier = args.send.then_some(Path::new("moshi-hook"));
    week_counts::run_week(
        &invocation.tools,
        &invocation.now,
        &invocation.week_baselines,
        notifier,
    )
}
