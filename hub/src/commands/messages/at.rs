//! Reads the flags of `hub at`.

use std::fs;
use std::path::PathBuf;

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::messages::timed::{self, AtRequest, Recipients};
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct AtArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The time today, such as 20:00
    #[arg(value_name = "HH:MM")]
    pub time: jiff::civil::Time,
    /// The sessions' agent names
    #[arg(
        long,
        num_args = 1..,
        required_unless_present = "all",
        conflicts_with = "all",
        value_name = "NAME"
    )]
    pub to: Vec<AgentName>,
    /// Every live worker, at that time
    #[arg(long)]
    pub all: bool,
    /// Read the message from this file
    #[arg(long, value_name = "PATH")]
    pub file: PathBuf,
}

pub fn run(args: &AtArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    let text = fs::read_to_string(&args.file).map_err(|source| HubError::File {
        path: args.file.clone(),
        source,
    })?;
    // clap lets exactly one of `--to` and `--all` through.
    let to = if args.all {
        Recipients::AllWorkers
    } else {
        Recipients::Names(
            args.to
                .iter()
                .map(|name| name.as_str().to_owned())
                .collect(),
        )
    };
    let request = AtRequest {
        time: args.time,
        to,
        file: args.file.clone(),
        text,
    };
    timed::run_at(&run, request, &invocation.now)
}
