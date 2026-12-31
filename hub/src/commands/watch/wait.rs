//! Reads the flags of `hub wait`.

use std::path::PathBuf;

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::commands::restart_watch;
use crate::shared::{AgentName, HubError, Outcome};
use crate::watch::wake_after_job::{self, WaitRequest};

#[derive(clap::Args)]
pub struct WaitArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// Your agent name
    pub name: AgentName,
    /// The job's process ID
    #[arg(long, required_unless_present = "file", conflicts_with = "file")]
    pub pid: Option<u32>,
    /// A file the job writes when it ends
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
    /// Prod me after this many minutes anyway
    #[arg(long, value_name = "MINUTES", value_parser = clap::value_parser!(u32).range(1..))]
    pub deadline: u32,
}

pub fn run(args: &WaitArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    let request = WaitRequest {
        name: args.name.clone(),
        pid: args.pid,
        file: args.file.clone(),
        deadline_minutes: args.deadline,
    };
    let mut outcome = wake_after_job::run_wait(&run, &request, &invocation.now)?;
    let watch_line = restart_watch(invocation, &run, invocation.tools.state_folder);
    outcome.lines.extend(watch_line);
    Ok(outcome)
}
