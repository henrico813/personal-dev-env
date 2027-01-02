//! Reads the flags of `hub approval`.

use std::io::Read;
use std::path::PathBuf;

use crate::commands::invocation::Invocation;
use crate::decisions::adapters::{self, AdapterStep};
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct ApprovalArgs {
    pub step: AdapterStep,
}

pub fn run(args: &ApprovalArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let mut call = String::new();
    (invocation.open_input)()
        .read_to_string(&mut call)
        .map_err(|source| HubError::File {
            path: PathBuf::from("standard input"),
            source,
        })?;
    adapters::run_approval_adapter(
        args.step,
        &call,
        &invocation.local_state,
        invocation.tools.projects_file,
        &invocation.now,
    )
}
