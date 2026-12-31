//! Reads the flags of `hub handoff`.

use std::path::PathBuf;

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::sessions::handing_off::{self, HandoffRequest, Harness};
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct HandoffArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The next hub's agent name
    pub name: AgentName,
    /// The handoff file for the next hub
    pub handoff: PathBuf,
    /// The program the next hub runs in; the default is this hub's
    ///
    /// In a --regent-model rule, the part after # is Pi's thinking
    /// level.
    #[arg(long, value_enum)]
    pub harness: Option<Harness>,
}

pub fn run(args: &HandoffArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    let poll = invocation.poll()?;
    let request = HandoffRequest {
        name: args.name.clone(),
        handoff: args.handoff.clone(),
        harness: args.harness,
        cwd: invocation.read_current_folder()?,
    };
    handing_off::run_handoff(&invocation.tools, &run, &request, &invocation.now, poll)
}
