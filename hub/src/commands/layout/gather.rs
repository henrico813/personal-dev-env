//! Reads the flags of `hub gather`, which takes none.

use crate::commands::invocation::Invocation;
use crate::layout::sidebar;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct GatherArgs {}

pub fn run(_args: &GatherArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    sidebar::run_gather(&invocation.tools)
}
