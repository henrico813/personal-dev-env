//! Reads the flags of `hub flag`.

use std::path::Path;

use crate::commands::invocation::Invocation;
use crate::layout::needs_you;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct FlagArgs {
    /// The session's agent name, or none
    /// for the session that runs this
    pub name: Option<AgentName>,
    /// One line on what the session waits for
    #[arg(long)]
    pub why: Option<String>,
}

pub fn run(
    args: &FlagArgs,
    machine: Option<&str>,
    invocation: &Invocation<'_>,
) -> Result<Outcome, HubError> {
    // A missing `--why` goes on as an empty reason, which the
    // command refuses in its own words and with exit code 3.
    needs_you::run_flag(
        &invocation.tools,
        args.name.as_ref(),
        args.why.as_deref().unwrap_or_default(),
        machine.is_none(),
        invocation.hub_run.as_deref().map(Path::new),
        &invocation.now,
    )
}
