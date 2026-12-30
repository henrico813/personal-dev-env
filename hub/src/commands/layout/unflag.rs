//! Reads the flags of `hub unflag`.

use crate::commands::invocation::Invocation;
use crate::layout::needs_you;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct UnflagArgs {
    /// The session's agent name
    pub name: AgentName,
    /// One line on why the wait ended
    #[arg(long)]
    pub why: Option<String>,
}

pub fn run(
    args: &UnflagArgs,
    machine: Option<&str>,
    invocation: &Invocation<'_>,
) -> Result<Outcome, HubError> {
    // A missing `--why` goes on as an empty reason, which the
    // command refuses in its own words and with exit code 3.
    needs_you::run_unflag(
        &invocation.tools,
        &args.name,
        args.why.as_deref().unwrap_or_default(),
        machine.is_none(),
        &invocation.now,
    )
}
