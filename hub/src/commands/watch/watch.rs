//! Reads the flags of `hub watch`.

use std::io;
use std::path::{Path, PathBuf};

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::shared::{HubError, Outcome};
use crate::watch::jobs::{self, JobPaths, RunBy};
use crate::watch::share::SharePaths;
use crate::watch::{self, WatchOptions, WatchStart, wakeups};

#[derive(clap::Args)]
pub struct WatchArgs {
    #[command(subcommand)]
    pub step: WatchStep,
}

#[derive(clap::Subcommand)]
pub enum WatchStep {
    /// Name this hub and start the watch
    ///
    /// Names the hub in this pane as the run's hub, so the watch serves
    /// the run, and starts the watch when none runs on this machine.
    /// Run it once when the hub starts.
    ///
    /// Run it in the hub's own pane.
    #[command(after_help = "Example: hub watch start")]
    Start {
        #[command(flatten)]
        run: RunArg,
    },
    /// Watch until stopped
    ///
    /// The watch itself, which checks every run on this machine until
    /// it is stopped. The hub-watch.service user unit runs it, and
    /// hub watch start starts it in the background when none runs.
    /// It does not return, so a hub runs hub watch start instead.
    #[command(after_help = "Example: hub watch run")]
    Run,
    /// Run one job now
    ///
    /// Runs the job NAME of ~/.config/pde/hub-jobs.toml and prints how
    /// it ended, such as job clean ok. It exits 0 however the job
    /// ends. The watch starts it for each due job. Run it by hand to
    /// try a job.
    ///
    /// The job's command gets this command's environment, with
    /// HUB_JOB=NAME added and HERDR_PANE_ID removed. It runs in a
    /// process group of its own. A job past its timeout gets SIGTERM.
    /// When hub watch job itself gets SIGINT, SIGTERM or SIGHUP, as
    /// from Ctrl-C or an install that restarts the watch, it passes
    /// that signal on to the job. Either way, a job that still runs
    /// 10 seconds later gets SIGKILL.
    #[command(after_help = "Example: hub watch job clean")]
    Job {
        /// The job's name in the job file
        name: String,
        /// Records the run as started by the watch, not by hand
        #[arg(long, hide = true)]
        by_watch: bool,
    },
    /// Hand each hub its new wakeups
    ///
    /// Reads the board once and hands each running hub the changes it
    /// must hear of, which are a pull request whose checks turned to
    /// fails, a finished approval request, a freed worker slot and a
    /// branch that needs a rebase. hub next prints each once. The watch
    /// starts it each minute. When another scan runs, it prints "a scan
    /// already runs".
    #[command(after_help = "Example: hub watch wake")]
    Wake,
}

pub fn run(args: &WatchArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    match &args.step {
        WatchStep::Start { run } => {
            let run = invocation.find_run(run)?;
            let start = WatchStart {
                program: invocation.find_this_program()?,
                runs_folder: invocation.local_state.clone(),
            };
            watch::run_watch_start(tools, &run, &start, &invocation.now)
        }
        WatchStep::Run => {
            let options = WatchOptions {
                poll: invocation.poll()?,
                checks: None,
                runs_folder: invocation.local_state.clone(),
                notifier: PathBuf::from("moshi-hook"),
                program: invocation.find_this_program()?,
                jobs: find_job_paths(&invocation.home, tools.state_folder),
                share: SharePaths {
                    share_file: invocation.home.join(".config/pde/hub-share.toml"),
                    clear_log: tools.state_folder.join("hub/share-clear.log"),
                },
            };
            // The watch log, or systemd's journal, gets this output.
            watch::run_watch(tools, &options, &mut io::stderr())
        }
        WatchStep::Job { name, by_watch } => {
            let by = if *by_watch { RunBy::Watch } else { RunBy::Hand };
            let stop = jobs::catch_stop_signals()?;
            jobs::run_job(
                &find_job_paths(&invocation.home, tools.state_folder),
                Path::new("moshi-hook"),
                name,
                by,
                invocation.now.timestamp(),
                &stop,
            )
        }
        WatchStep::Wake => {
            let runs_folder = &invocation.local_state;
            // The watch's `wake.log` gets this output.
            wakeups::run_watch_wake(tools, runs_folder, &invocation.now, &mut io::stderr())
        }
    }
}

/// Returns the job file, which chezmoi installs, and the folder where
/// `hub watch job` keeps each job's runs.
fn find_job_paths(home: &Path, state_folder: &Path) -> JobPaths {
    JobPaths {
        job_file: home.join(".config/pde/hub-jobs.toml"),
        folder: state_folder.join("hub/jobs"),
    }
}
