//! Reads the flags of `hub note`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::messages::reports;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct NoteArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The line to add
    pub text: String,
}

pub fn run(args: &NoteArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    reports::run_note(&run, &args.text, &invocation.now)
}
