//! Reads the flags of `hub picks`.

use crate::commands::cli::parse_question_number;
use crate::commands::invocation::Invocation;
use crate::decisions::pick_list;
use crate::external::cards::CardKey;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct PicksArgs {
    #[command(subcommand)]
    pub action: Option<PicksAction>,
}

// `hub picks` alone lists the picks. Hubs run these actions to file or
// switch one.
#[derive(clap::Subcommand)]
pub enum PicksAction {
    /// Turn a question into a pick
    ///
    /// Adds a Pick line under the title of the card's open question,
    /// with the choice its Recommended line starts with. It refuses an
    /// item that has a Pick line already, a Recommended line that names
    /// no single choice, and, while the user is here, a card on no live
    /// auto run's list. Run it for a question already open when the
    /// work should go on.
    #[command(after_help = "Example: hub picks add DEMO-KB-007 Q3")]
    Add {
        /// The card's key, such as DEMO-KB-007
        key: CardKey,
        /// The question's number on the card, such as Q3
        #[arg(value_parser = parse_question_number)]
        number: u32,
    },
    /// Switch a pick to another choice
    ///
    /// Adds a Pick line with LABEL under the item's title, above its other
    /// lines, and a pick-changed note with REASON to the card's Log. LABEL
    /// must be a choice of the question, in its own letter case. An auto
    /// hub runs it when a rule or decision of the user names another
    /// choice, so it refuses a card on no live auto run's list.
    ///
    /// The old Pick line stays below the new one, and the first Pick
    /// line is the pick.
    #[command(
        after_help = "Example: hub picks change DEMO-KB-007 \\\n  Q3 B \"the user's rule names B\""
    )]
    Change {
        /// The card's key, such as DEMO-KB-007
        key: CardKey,
        /// The question's number on the card, such as Q3
        #[arg(value_parser = parse_question_number)]
        number: u32,
        /// The new choice's label, such as B
        label: String,
        /// Why, on one line
        reason: String,
    },
}

pub fn run(args: &PicksArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    match &args.action {
        None => pick_list::run_picks(tools),
        Some(PicksAction::Add { key, number }) => pick_list::run_picks_add(tools, key, *number),
        Some(PicksAction::Change {
            key,
            number,
            label,
            reason,
        }) => pick_list::run_picks_change(tools, key, *number, label, reason),
    }
}
