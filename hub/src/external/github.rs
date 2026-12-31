//! Calls `gh` to learn whether a pull request merged. `gh` is
//! GitHub's command. `hub rules` uses it for rules that end at a
//! merge.

use std::path::PathBuf;
use std::process::Command;

/// Asks GitHub about pull requests. `GhCli` runs the real `gh`; tests
/// use `InMemoryPullRequests` from `tests/common`.
pub trait PullRequests {
    /// Returns whether pull request `number` of `repo`, such as
    /// `owner/name`, merged. The error is a reason to show the user,
    /// such as a pull request closed without a merge.
    fn is_merged(&self, repo: &str, number: u32) -> Result<bool, String>;
}

/// Runs the `gh` command.
pub struct GhCli {
    program: PathBuf,
}

impl GhCli {
    /// Runs `program`, which `main` gives as `gh`.
    pub fn new(program: PathBuf) -> GhCli {
        GhCli { program }
    }
}

impl PullRequests for GhCli {
    fn is_merged(&self, repo: &str, number: u32) -> Result<bool, String> {
        let output = Command::new(&self.program)
            .args(["pr", "view", &number.to_string(), "--repo", repo])
            .args(["--json", "state", "--jq", ".state"])
            .output()
            .map_err(|error| format!("cannot run gh: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(if stderr.is_empty() {
                format!("gh ended with {}", output.status)
            } else {
                stderr
            });
        }
        match String::from_utf8_lossy(&output.stdout).trim() {
            "MERGED" => Ok(true),
            // A rule waiting on it would otherwise stay live, unseen.
            "CLOSED" => Err(format!("{repo}#{number} closed without a merge")),
            "OPEN" => Ok(false),
            other => Err(format!("gh answered '{other}'")),
        }
    }
}
