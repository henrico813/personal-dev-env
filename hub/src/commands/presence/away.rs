//! Reads the flags of `hub away`, which takes none.

use crate::commands::invocation::Invocation;
use crate::presence;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct AwayArgs {}

pub fn run(_args: &AwayArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    presence::run_away(&invocation.tools, &invocation.now)
}
