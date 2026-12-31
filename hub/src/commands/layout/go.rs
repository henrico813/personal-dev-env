//! Reads the flags of `hub go`.

use crate::commands::invocation::Invocation;
use crate::layout::sidebar;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct GoArgs {
    /// The session to show, or none for the next hub
    pub name: Option<AgentName>,
}

pub fn run(args: &GoArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    sidebar::run_go(&invocation.tools, args.name.as_ref())
}
