//! Reads the flags of `hub back`, which takes none.

use crate::commands::invocation::Invocation;
use crate::presence;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct BackArgs {}

pub fn run(_args: &BackArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    presence::run_back(&invocation.tools, &invocation.now)
}
