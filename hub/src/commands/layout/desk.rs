//! Reads the flags of `hub desk`.

use crate::commands::invocation::Invocation;
use crate::layout::sidebar;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct DeskArgs {
    #[command(subcommand)]
    pub step: Option<DeskStep>,
}

// `hub desk` alone makes the desk. Hubs run these steps only when the
// user asks, as the `herdr-hub` skill says.
#[derive(clap::Subcommand)]
pub enum DeskStep {
    /// Put an agent on the desk
    ///
    /// Moves the agent's pane into the desk as its last tab, named
    /// after the agent. The go to agent list then shows it below the
    /// hubs, and after a Herdr restart too.
    #[command(after_help = "Example: hub desk add routine")]
    Add {
        /// The agent's name
        name: AgentName,
    },
    /// Take an agent off the desk
    ///
    /// Moves the agent's pane out of the desk into a new workspace
    /// named after the agent. The go to agent list then shows it only
    /// while it waits on the user.
    #[command(after_help = "Example: hub desk rm routine")]
    Rm {
        /// The agent's name
        name: AgentName,
    },
    /// Set an agent's place on the desk
    ///
    /// Moves the agent's tab so it is the Nth agent on the desk, 1
    /// first. The go to agent list shows the desk in this order.
    #[command(after_help = "Example: hub desk move routine 1")]
    Move {
        /// The agent's name
        name: AgentName,
        /// Its place among the desk's agents, 1 first
        place: usize,
    },
}

pub fn run(args: &DeskArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    match &args.step {
        None => sidebar::run_desk(tools, &invocation.home),
        Some(DeskStep::Add { name }) => sidebar::run_desk_add(tools, name),
        Some(DeskStep::Rm { name }) => sidebar::run_desk_rm(tools, name),
        Some(DeskStep::Move { name, place }) => sidebar::run_desk_move(tools, name, *place),
    }
}
