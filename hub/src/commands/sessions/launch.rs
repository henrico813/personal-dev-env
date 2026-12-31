//! Reads the flags of `hub launch`.

use std::path::PathBuf;

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::sessions::launching::{self, LaunchMode, LaunchRequest, WorkerStart};
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct LaunchArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The worker's agent name, such as demo-kb-007-impl
    pub name: AgentName,
    /// The handoff file the worker reads first
    pub handoff: PathBuf,
    /// The program the worker runs in; the default is opencode
    ///
    /// An agy worker starts with --dangerously-skip-permissions and
    /// trusts the current folder for its session only, so it stops at
    /// no approval or folder trust prompt. It gets its title through
    /// /rename, and its card gets no session link, since Herdr reports
    /// no session ID for agy.
    #[arg(long, value_enum)]
    pub harness: Option<WorkerHarness>,
    /// The worker's model, required for opencode
    ///
    /// For opencode it holds the effort, such as provider/model#high.
    /// For agy it is a name that agy models lists, and without it agy
    /// runs its default model.
    #[arg(long, required_unless_present_any = ["successor", "harness"])]
    pub model: Option<String>,
    /// Open in the workspace with this label, made when missing
    #[arg(long, value_name = "LABEL")]
    pub workspace: Option<String>,
    /// Start this session's successor beside it, on its model
    ///
    /// A worker runs it when hub watch asks it to hand off. The next
    /// session opens in a new tab of the caller's workspace, on the
    /// model and effort of the caller's newest reply, and the caller's
    /// "needs you" mark goes. The caller is the agent whose session
    /// runs the command, found by OPENCODE_SESSION_ID, else by
    /// PI_SESSION_FILE. A Pi caller is refused. The card and notes.md
    /// get the same records as without --successor. hub watch then
    /// watches the next session and no longer the caller.
    #[arg(long, conflicts_with_all = ["harness", "model", "workspace"])]
    pub successor: bool,
}

/// A value of `--harness`, named as Herdr names the program.
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum WorkerHarness {
    /// Runs the worker in OpenCode
    #[value(name = "opencode")]
    OpenCode,
    /// Runs the worker in Antigravity
    Agy,
}

pub fn run(args: &LaunchArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    let mode = if args.successor {
        LaunchMode::Successor
    } else {
        LaunchMode::Worker {
            start: choose_worker_start(args.harness, args.model.clone())?,
            workspace: args.workspace.clone(),
        }
    };
    let request = LaunchRequest {
        name: args.name.clone(),
        handoff: args.handoff.clone(),
        mode,
        cwd: invocation.read_current_folder()?,
    };
    launching::run_launch(&invocation.tools, &run, &request, &invocation.now)
}

/// Returns what `hub launch` starts a worker in. Clap lets
/// `--harness opencode` through with no `--model`, so this refuses it.
fn choose_worker_start(
    harness: Option<WorkerHarness>,
    model: Option<String>,
) -> Result<WorkerStart, HubError> {
    match (harness.unwrap_or(WorkerHarness::OpenCode), model) {
        (WorkerHarness::OpenCode, Some(model)) => Ok(WorkerStart::OpenCode { model }),
        (WorkerHarness::OpenCode, None) => Err(HubError::Usage(
            "--model is required for an OpenCode worker".to_owned(),
        )),
        (WorkerHarness::Agy, model) => Ok(WorkerStart::Agy { model }),
    }
}
