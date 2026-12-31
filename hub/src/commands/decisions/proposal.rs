//! Reads the flags of `hub proposal`.

use std::path::PathBuf;

use crate::commands::invocation::Invocation;
use crate::decisions::proposal_decisions;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct ProposalArgs {
    #[command(subcommand)]
    pub command: ProposalCommand,
}

#[derive(clap::Subcommand)]
pub enum ProposalCommand {
    /// Print the waiting proposals
    ///
    /// Prints each waiting proposal's ID, its card key or [NEW CARD],
    /// its title and its text. With --json it prints the list that
    /// /qg reads, each entry with the card as it is now.
    #[command(after_help = "Example: hub proposal list")]
    List {
        /// Print the list as JSON
        #[arg(long)]
        json: bool,
    },
    /// Write a proposal to its card
    ///
    /// Only the user runs this, in /qg or by typing it. Replaces the
    /// draft's Context and Acceptance Criteria with the proposal's,
    /// or makes the suggested new card as a draft. Exit 3 with "card
    /// changed since the proposal" means the card was edited or left
    /// draft after the proposal was made; no card is written then.
    #[command(after_help = "Example: hub proposal accept 0a1b \\\n  --to-todo")]
    Accept {
        /// The proposal's ID, as hub proposal list prints it
        #[arg(value_name = "ID")]
        id: String,
        /// Move the rewritten card to todo
        #[arg(long)]
        to_todo: bool,
    },
    /// Replace a proposal's text from a file
    ///
    /// FILE holds the card text that hub proposal list prints below
    /// the proposal's ID line, with the user's changes. Exit 3 leaves
    /// the proposal as it was. It means FILE has no title, Context or
    /// criterion, holds a line hub would drop or gives a rewrite a new
    /// title, no proposal has the ID, or hub groom is saving proposals.
    #[command(after_help = "Example: hub proposal edit 0a1b \\\n  rewrite.md")]
    Edit {
        /// The proposal's ID, as hub proposal list prints it
        #[arg(value_name = "ID")]
        id: String,
        /// The edited card text
        #[arg(value_name = "FILE")]
        file: PathBuf,
    },
    /// Drop a proposal and keep the reason
    ///
    /// Saves the reason, so hub groom does not suggest the same
    /// proposal again, and removes the proposal. No card changes.
    #[command(after_help = "Example: hub proposal decline 0a1b \\\n  --reason \"too broad\"")]
    Decline {
        /// The proposal's ID, as hub proposal list prints it
        #[arg(value_name = "ID")]
        id: String,
        /// Why the proposal is declined, in one line
        #[arg(long, value_name = "TEXT")]
        reason: String,
    },
}

pub fn run(args: &ProposalArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let now = invocation.now.timestamp();
    match &args.command {
        ProposalCommand::List { json } => proposal_decisions::print_proposal_list(tools, *json),
        ProposalCommand::Accept { id, to_todo } => {
            proposal_decisions::accept_proposal(tools, id, *to_todo, now)
        }
        ProposalCommand::Edit { id, file } => {
            proposal_decisions::edit_proposal(tools, id, file, now)
        }
        ProposalCommand::Decline { id, reason } => {
            proposal_decisions::decline_proposal(tools, id, reason, now)
        }
    }
}
