//! Reads the flags of `hub waiting`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::decisions::waiting_list;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct WaitingArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// Label only the hub's sidebar row, with N and, while the user is
    /// away, the word "away". regent runs it after each board read.
    #[arg(long, value_name = "N")]
    pub set_count: Option<usize>,
    /// Print the count and the wait list as one line of JSON
    #[arg(long, conflicts_with = "set_count")]
    pub json: bool,
}

pub fn run(args: &WaitingArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let now = &invocation.now;
    // Every hub on this PC shares the question numbers, so `--run` goes unread.
    match (args.set_count, args.json) {
        (Some(count), _) => waiting_list::run_set_count(tools, count),
        (None, true) => waiting_list::run_waiting_json(tools, now),
        (None, false) => waiting_list::run_waiting(tools, now),
    }
}
