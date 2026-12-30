//! Reads the flags of `hub read`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::external::cards::CardKey;
use crate::messages::reports::{self, CardChoice, ReadRequest};
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct ReadArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The session's agent name
    pub name: AgentName,
    /// Add this line to notes.md
    #[arg(long)]
    pub note: Option<String>,
    /// Also add the note to the card, from the name or this key
    // `None` without `--card`, `Some(None)` for `--card` alone.
    #[arg(long, value_name = "KEY", requires = "note")]
    pub card: Option<Option<CardKey>>,
}

pub fn run(args: &ReadArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    let request = ReadRequest {
        name: args.name.clone(),
        note: args.note.clone(),
        card: match &args.card {
            None => CardChoice::NoCard,
            Some(None) => CardChoice::FromName,
            Some(Some(key)) => CardChoice::Given(key.clone()),
        },
    };
    reports::run_read(&invocation.tools, &run, &request, &invocation.now)
}
