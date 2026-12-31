//! Reads the flags of `hub requests`.

use crate::commands::invocation::Invocation;
use crate::decisions::request_files;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct RequestsArgs {
    /// Print the same facts as JSON
    #[arg(long)]
    pub json: bool,
}

pub fn run(args: &RequestsArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    request_files::run_requests(&invocation.tools, args.json, invocation.now.timestamp())
}
