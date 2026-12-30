//! Reads the flags of `hub restore`.

use crate::commands::invocation::Invocation;
use crate::layout::sidebar;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct RestoreArgs {
    /// Also run hub board in the desk's first pane when its shell
    /// runs nothing
    #[arg(long)]
    pub start_board: bool,
}

pub fn run(args: &RestoreArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    sidebar::run_restore(&invocation.tools, args.start_board)
}
