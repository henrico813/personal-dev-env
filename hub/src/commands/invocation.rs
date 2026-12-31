//! Holds what one command gets from outside the program.

use std::ffi::OsString;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Zoned;

use crate::commands::cli::{AutoRunArg, Cli, RunArg};
use crate::shared::run_folder::RunFolder;
use crate::shared::run_folder_search::find_run_folder;
use crate::shared::{HubError, OwnedTools, Tools};

/// How often `run_next` checks for news, the watch checks the
/// workers, and `run_handoff` checks for the next hub's first reply,
/// when `HUB_POLL_SECONDS` is not set.
const DEFAULT_POLL: Duration = Duration::from_secs(5);

/// Built by `main.rs`; tests build one with doubles. Each value is
/// raw, so only the command that needs it can fail on it.
pub struct Invocation<'a> {
    pub tools: Tools<'a>,
    /// `HUB_RUN`, when set and not empty.
    pub hub_run: Option<OsString>,
    /// `~/.local/state`, where every run folder lives.
    pub local_state: PathBuf,
    pub home: PathBuf,
    pub now: Zoned,
    /// `HUB_POLL_SECONDS` as read, not yet checked.
    pub poll_seconds: Option<OsString>,
    /// `env::current_exe()` as read, which the watch runs again.
    pub this_program: io::Result<PathBuf>,
    /// `env::current_dir()` as read, where new sessions open.
    pub current_folder: io::Result<PathBuf>,
    /// The user's own baselines for `hub week`.
    pub week_baselines: PathBuf,
    /// `hub-factory.toml`, which holds each project's check profile.
    pub factory_file: PathBuf,
    /// Opens standard input; tests return `io::empty()`.
    pub open_input: fn() -> Box<dyn BufRead>,
    /// Builds a second set of outside systems for the live board,
    /// whose reader thread owns them.
    pub read_owned_tools: fn(&Cli) -> OwnedTools,
}

impl Invocation<'_> {
    /// `--run`, else `HUB_RUN`, else this machine's hub.
    pub fn find_run(&self, run: &RunArg) -> Result<RunFolder, HubError> {
        find_run_folder(
            run.run.as_deref(),
            self.hub_run.as_deref(),
            Some(&self.local_state),
        )
    }

    /// `--run`, else `HUB_RUN`; never guesses an auto run's folder.
    pub fn find_auto_run(&self, run: &AutoRunArg) -> Result<RunFolder, HubError> {
        find_run_folder(run.run.as_deref(), self.hub_run.as_deref(), None)
    }

    /// Checks `poll_seconds`, such as `0.5` for half a second, else
    /// returns five seconds.
    pub fn poll(&self) -> Result<Duration, HubError> {
        let Some(text) = &self.poll_seconds else {
            return Ok(DEFAULT_POLL);
        };
        let text = text.to_string_lossy();
        text.parse::<f64>()
            .ok()
            .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
            .ok_or_else(|| {
                HubError::Usage(format!(
                    "HUB_POLL_SECONDS is {text}, not a number of seconds"
                ))
            })
    }

    /// Returns the folder this command runs in, where the sessions it
    /// starts open.
    pub fn read_current_folder(&self) -> Result<PathBuf, HubError> {
        read_raw_path(&self.current_folder, ".")
    }

    /// Returns this program's path. `hub watch start` runs it again in
    /// the background as `hub watch run`, and the watch runs it as
    /// `hub watch job NAME`.
    pub fn find_this_program(&self) -> Result<PathBuf, HubError> {
        read_raw_path(&self.this_program, "hub")
    }
}

/// Returns the path, or the read's error as a file error on `shown`.
/// `io::Error` cannot be cloned, so the error is rebuilt from its kind
/// and text.
fn read_raw_path(raw: &io::Result<PathBuf>, shown: &str) -> Result<PathBuf, HubError> {
    match raw {
        Ok(path) => Ok(path.clone()),
        Err(error) => Err(HubError::File {
            path: Path::new(shown).to_owned(),
            source: io::Error::new(error.kind(), error.to_string()),
        }),
    }
}
