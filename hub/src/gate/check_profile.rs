//! Reads and runs a project's check profile.
//! A profile is one `[project.<Name>]` table of the factory file.
//!
//! ```toml
//! [project.DevEnv]
//! checks = ["make -C hub check"]
//! check_timeout = "30m"
//! ```

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use jiff::SignedDuration;
use serde::Deserialize;

use crate::shared::HubError;
use crate::shared::events::CheckRun;
use crate::watch::jobs::{self, GroupEnd};

/// How long one check may run when the profile sets no `check_timeout`.
const DEFAULT_CHECK_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// The exit saved for a check stopped at its timeout, as `timeout(1)`
/// gives.
const TIMED_OUT_EXIT: i32 = 124;

/// The exit saved for a check whose shell cannot start.
const NOT_STARTED_EXIT: i32 = 127;

/// One project's checks, each a shell command line.
#[derive(Debug)]
pub(crate) struct CheckProfile {
    pub checks: Vec<String>,
    pub timeout: Duration,
}

/// What the factory file says for one project.
#[derive(Debug)]
pub(crate) enum ProfileRead {
    /// No file, or no `checks` key for the project.
    NoGate,
    Found(CheckProfile),
    /// The refusal's lines after its first, such as
    /// `checks is empty for DevEnv` and the file.
    Broken(Vec<String>),
}

/// The keys of one `[project.<Name>]` table. Any other key is ignored.
#[derive(Deserialize)]
struct ProjectTable {
    checks: Option<Vec<String>>,
    check_timeout: Option<String>,
}

/// Reads the profile of `project`. Only that project's table is read
/// with types, so another table, such as a later `[queue]`, never
/// breaks this project's gate.
pub(crate) fn read_check_profile(file: &Path, project: &str) -> Result<ProfileRead, HubError> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(ProfileRead::NoGate),
        Err(source) => {
            return Err(HubError::File {
                path: file.to_owned(),
                source,
            });
        }
    };
    let file_line = file.display().to_string();
    let make_broken = |why: String| {
        let lines = [
            "check profile does not parse".to_owned(),
            file_line.clone(),
            why,
        ];
        ProfileRead::Broken(lines.to_vec())
    };
    let table: toml::Table = match toml::from_str(&text) {
        Ok(table) => table,
        Err(error) => return Ok(make_broken(error.message().to_owned())),
    };
    let row = table
        .get("project")
        .and_then(|projects| projects.get(project));
    let Some(row) = row else {
        return Ok(ProfileRead::NoGate);
    };
    let row: ProjectTable = match row.clone().try_into() {
        Ok(row) => row,
        Err(error) => {
            return Ok(make_broken(format!(
                "[project.{project}] {}",
                error.message()
            )));
        }
    };
    let Some(checks) = row.checks else {
        return Ok(ProfileRead::NoGate);
    };
    if checks.is_empty() {
        let lines = [format!("checks is empty for {project}"), file_line];
        return Ok(ProfileRead::Broken(lines.to_vec()));
    }
    let timeout = match row.check_timeout.as_deref().map(parse_check_timeout) {
        None => DEFAULT_CHECK_TIMEOUT,
        Some(Some(timeout)) => timeout,
        Some(None) => {
            return Ok(make_broken(
                "check_timeout is not a time such as 30m".to_owned(),
            ));
        }
    };
    Ok(ProfileRead::Found(CheckProfile { checks, timeout }))
}

/// Runs each check in `worktree` as `sh -c CHECK`, in a process group
/// of its own, with all output in `log`. Every check runs, also after
/// one failed. A check that a signal ended gets 128 plus the signal's
/// number, never 0.
///
/// Returns `None` when `stop` caught a signal. The running check's
/// group is then stopped and no later check runs. A check that ends by
/// itself gets no signal, so a program it left in the background keeps
/// running.
pub(crate) fn run_checks(
    profile: &CheckProfile,
    worktree: &Path,
    log: &Path,
    stop: &AtomicUsize,
) -> Result<Option<Vec<CheckRun>>, HubError> {
    let wrap_log_error = |source| HubError::File {
        path: log.to_owned(),
        source,
    };
    let mut output = File::create(log).map_err(wrap_log_error)?;
    let mut runs = Vec::new();
    for check in &profile.checks {
        writeln!(output, "$ {check}").map_err(wrap_log_error)?;
        let spawned = Command::new("sh")
            .arg("-c")
            .arg(check)
            .current_dir(worktree)
            .stdin(Stdio::null())
            .stdout(output.try_clone().map_err(wrap_log_error)?)
            .stderr(output.try_clone().map_err(wrap_log_error)?)
            .process_group(0)
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                writeln!(output, "cannot run sh: {error}").map_err(wrap_log_error)?;
                runs.push(CheckRun {
                    cmd: check.clone(),
                    exit: NOT_STARTED_EXIT,
                });
                continue;
            }
        };
        let end = jobs::wait_or_stop_group(&mut child, profile.timeout, stop);
        let exit = match end.map_err(wrap_log_error)? {
            GroupEnd::Exited(status) => status
                .code()
                .unwrap_or_else(|| 128 + status.signal().unwrap_or_default()),
            GroupEnd::TimedOut => TIMED_OUT_EXIT,
            GroupEnd::Interrupted => return Ok(None),
        };
        runs.push(CheckRun {
            cmd: check.clone(),
            exit,
        });
    }
    Ok(Some(runs))
}

/// Reads a time longer than zero, written as `timeout` is in
/// `hub-jobs.toml`, such as `30m` or `2h`.
fn parse_check_timeout(text: &str) -> Option<Duration> {
    let time = text.parse::<SignedDuration>().ok()?;
    time.is_positive().then(|| time.unsigned_abs())
}
