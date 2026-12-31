//! Reads the flags of `hub timeline`.

use crate::commands::invocation::Invocation;
use crate::external::cards::CardKey;
use crate::history::card_history;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct TimelineArgs {
    /// The card's key, such as DEMO-KB-007
    pub key: CardKey,
    /// Print one JSON object for each entry
    #[arg(long)]
    pub json: bool,
}

pub fn run(args: &TimelineArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    card_history::run_timeline(&invocation.tools, &args.key, args.json, &invocation.now)
}
