//! Reads the flags of `hub queue`.

use std::num::NonZeroUsize;

use jiff::Timestamp;

use crate::commands::invocation::Invocation;
use crate::external::cards::CardKey;
use crate::sessions::pickup::{self, QueuePlace};
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct QueueArgs {
    #[command(subcommand)]
    pub step: QueueStep,
}

#[derive(clap::Subcommand)]
pub enum QueueStep {
    /// Queue a todo card to start when a slot opens
    ///
    /// Saves the card last in the pickup queue with the hash of its
    /// criteria, and refuses a card that hub start would refuse. To
    /// approve a queued card's changed criteria, run it again. Only the
    /// user runs it.
    #[command(after_help = "Example: hub queue add DEMO-KB-007")]
    Add {
        /// The todo card's key, such as DEMO-KB-007
        key: CardKey,
    },
    /// Take a card off the pickup queue
    ///
    /// Removes the card and keeps the order of the others.
    #[command(after_help = "Example: hub queue remove DEMO-KB-007")]
    Remove {
        /// The queued card's key
        key: CardKey,
    },
    /// Print the pickup queue
    ///
    /// Prints whether the queue is on and today's starts, then one
    /// line per queued card in order, then the recent starts.
    #[command(after_help = "Example: hub queue list")]
    List,
    /// Change a queued card's place
    ///
    /// Moves the card one place up or down, or to place N, where 1
    /// starts first.
    #[command(after_help = "Example: hub queue move DEMO-7 --to 1")]
    Move {
        /// The queued card's key
        key: CardKey,
        #[command(flatten)]
        place: PlaceArgs,
    },
    /// Turn the pickup queue on
    ///
    /// Sets the queue on, so the queued cards may start, and forgets its
    /// failed starts. Only the user runs it.
    #[command(after_help = "Example: hub queue start")]
    Start,
    /// Turn the pickup queue off
    ///
    /// Keeps every queued card and starts none until hub queue start.
    #[command(after_help = "Example: hub queue pause")]
    Pause,
}

/// The one place flag of `hub queue move`.
#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub struct PlaceArgs {
    /// Move the card one place up
    #[arg(long)]
    pub up: bool,
    /// Move the card one place down
    #[arg(long)]
    pub down: bool,
    /// Move the card to place N, where 1 is first
    #[arg(long, value_name = "N")]
    pub to: Option<NonZeroUsize>,
}

impl PlaceArgs {
    /// Returns the place the flags name. Clap lets exactly one through.
    fn to_place(&self) -> QueuePlace {
        match (self.up, self.down, self.to) {
            (_, _, Some(number)) => QueuePlace::To(number.get()),
            (true, _, None) => QueuePlace::Up,
            (false, _, None) => QueuePlace::Down,
        }
    }
}

pub fn run(args: &QueueArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let now = &invocation.now;
    match &args.step {
        QueueStep::Add { key } => pickup::run_queue_add(tools, key, now, Timestamp::now),
        QueueStep::Remove { key } => pickup::run_queue_remove(tools, key, now),
        QueueStep::List => pickup::run_queue_list(tools, now),
        QueueStep::Move { key, place } => pickup::run_queue_move(tools, key, place.to_place(), now),
        QueueStep::Start => pickup::run_queue_start(tools, now),
        QueueStep::Pause => pickup::run_queue_pause(tools),
    }
}
