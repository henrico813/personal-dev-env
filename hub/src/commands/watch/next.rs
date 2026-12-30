//! Reads the flags of `hub next`.

use std::time::Duration;

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::shared::{HubError, Outcome};
use crate::watch::news::{self, NextOptions};

#[derive(clap::Args)]
pub struct NextArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// Give up after this many seconds
    #[arg(long, value_name = "SECONDS")]
    pub timeout: Option<f64>,
    /// Print the news as JSON
    #[arg(long)]
    pub json: bool,
    /// Start old hubs' session reviews, which are off by default
    #[arg(long)]
    pub start_reviews: bool,
}

pub fn run(args: &NextArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    let timeout = match args.timeout {
        Some(seconds) => Some(Duration::try_from_secs_f64(seconds).map_err(|_| {
            HubError::Usage(format!("--timeout {seconds} is not a number of seconds"))
        })?),
        None => None,
    };
    let options = NextOptions {
        timeout,
        poll: invocation.poll()?,
        json: args.json,
        process_id: std::process::id(),
        cwd: invocation.read_current_folder()?,
        start_reviews: args.start_reviews,
    };
    news::run_next(&invocation.tools, &run, &options)
}
