//! Starts the groomer, a model given only tools that read. It
//! suggests new cards and changes to draft cards. `Groomer::suggest`
//! is its one call. `OpenCodeGroomer` runs a real session, and tests
//! use a double. It sits here and not in `decisions/`, since `Tools`
//! holds it and `shared/` names no capability.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// How long one groomer session may run before it is stopped.
const SESSION_LIMIT: Duration = Duration::from_secs(600);

/// The groomer's permission rules, saved as `.opencode/opencode.json`
/// in its own folder and passed in `OPENCODE_CONFIG_CONTENT`, which
/// OpenCode reads after every config file but `/etc/opencode`. The
/// last rule that matches wins, so the first rule denies every tool
/// and the rest give back reading, except of `.env` files. An `allow`
/// rule in `/etc/opencode` or on an agent would still win.
const READ_ONLY_CONFIG: &str = r#"{
  "permissions": [
    {"action": "*", "resource": "*", "effect": "deny"},
    {"action": "read", "resource": "*", "effect": "allow"},
    {"action": "read", "resource": "*.env", "effect": "deny"},
    {"action": "read", "resource": "*.env.*", "effect": "deny"},
    {"action": "glob", "resource": "*", "effect": "allow"},
    {"action": "skill", "resource": "*", "effect": "allow"},
    {"action": "external_directory", "resource": "*", "effect": "allow"}
  ]
}
"#;

/// What one groomer session is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroomRequest {
    /// The model and its effort, such as `demo/model#medium`.
    pub model: String,
    /// The task, which names the folder to read and the reply's form.
    pub message: String,
    /// What the session reads as `bundle.md`, such as the goal notes
    /// and the drafts.
    pub bundle: String,
}

/// Why a groomer session gave no reply, such as a model that is not
/// available.
#[derive(Debug)]
pub struct GroomerError(pub String);

/// A model session that is given only tools that read, and replies.
pub trait Groomer {
    /// Runs one session and returns its whole reply.
    fn suggest(&self, request: &GroomRequest) -> Result<String, GroomerError>;
}

/// Runs the groomer as `opencode run` in a folder of its own.
pub struct OpenCodeGroomer {
    program: PathBuf,
    /// Where each session's folder is made, `~/.local/state/pde/hub`.
    work_root: PathBuf,
}

impl OpenCodeGroomer {
    pub fn new(program: PathBuf, work_root: PathBuf) -> OpenCodeGroomer {
        OpenCodeGroomer { program, work_root }
    }
}

impl Groomer for OpenCodeGroomer {
    /// Makes `groomer.<process id>` under the work root, runs the
    /// session there and removes the folder, whether or not it worked.
    fn suggest(&self, request: &GroomRequest) -> Result<String, GroomerError> {
        let folder = self
            .work_root
            .join(format!("groomer.{}", std::process::id()));
        let reply = run_session(&self.program, &folder, request)
            .map_err(|error| GroomerError(format!("{}: {error}", self.program.display())));
        let _ = fs::remove_dir_all(&folder);
        reply?
    }
}

/// Runs `PROGRAM run --standalone -m MODEL --file bundle.md MESSAGE`
/// in `folder` and returns its standard output. The output goes to
/// files, so a long reply cannot fill a pipe while this waits.
fn run_session(
    program: &Path,
    folder: &Path,
    request: &GroomRequest,
) -> io::Result<Result<String, GroomerError>> {
    let config_folder = folder.join(".opencode");
    fs::create_dir_all(&config_folder)?;
    // A plain `opencode.json` here would lose to an `.opencode` folder
    // above. The user's own config still names the model providers.
    fs::write(config_folder.join("opencode.json"), READ_ONLY_CONFIG)?;
    fs::write(folder.join("bundle.md"), &request.bundle)?;
    let reply_file = folder.join("reply.txt");
    let progress_file = folder.join("progress.txt");
    let mut child = build_session_command(program, folder, request)
        .stdout(File::create(&reply_file)?)
        .stderr(File::create(&progress_file)?)
        .spawn()?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= SESSION_LIMIT {
            child.kill()?;
            child.wait()?;
            return Ok(Err(GroomerError(format!(
                "the groomer ran past {} minutes",
                SESSION_LIMIT.as_secs() / 60
            ))));
        }
        thread::sleep(Duration::from_millis(200));
    };
    if !status.success() {
        // Not `read_to_string`, which would hide the exit status
        // behind an error when the text is not UTF-8.
        let progress = fs::read(&progress_file)?;
        let progress = String::from_utf8_lossy(&progress);
        let last_line = progress.lines().last().unwrap_or("no error text");
        return Ok(Err(GroomerError(format!(
            "the groomer stopped ({status}): {last_line}"
        ))));
    }
    fs::read_to_string(&reply_file).map(Ok)
}

/// Builds `PROGRAM run` for one session in `folder`. An inherited
/// `OPENCODE_CONFIG_CONTENT`, or a variable that skips the folder's
/// config file, cannot replace the permission rules.
fn build_session_command(program: &Path, folder: &Path, request: &GroomRequest) -> Command {
    let mut command = Command::new(program);
    command
        .args(["run", "--standalone", "-m", &request.model])
        .args(["--file", "bundle.md"])
        .arg(&request.message)
        .current_dir(folder)
        .stdin(Stdio::null())
        // Either variable makes OpenCode skip the folder's config file.
        .env_remove("OPENCODE_DISABLE_PROJECT_CONFIG")
        .env_remove("OPENCODE_CONFIG_PROJECT_DISABLE")
        // OpenCode reads this text after the folder's config file, so an
        // inherited value would override the folder's rules.
        .env("OPENCODE_CONFIG_CONTENT", READ_ONLY_CONFIG);
    command
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsStr;
    use std::path::Path;

    use super::{GroomRequest, READ_ONLY_CONFIG, build_session_command};

    /// A `hub groom` started from a shell or job that sets one of these
    /// variables would give the groomer the user's own tools, unwatched.
    #[test]
    fn build_session_command_overrides_inherited_opencode_variables() {
        let request = GroomRequest {
            model: "demo/small".to_owned(),
            message: "Suggest cards.".to_owned(),
            bundle: String::new(),
        };

        let command =
            build_session_command(Path::new("opencode"), Path::new("groomer.1"), &request);

        let envs: BTreeMap<&OsStr, Option<&OsStr>> = command.get_envs().collect();
        let expected = BTreeMap::from([
            (
                OsStr::new("OPENCODE_CONFIG_CONTENT"),
                Some(OsStr::new(READ_ONLY_CONFIG)),
            ),
            (OsStr::new("OPENCODE_CONFIG_PROJECT_DISABLE"), None),
            (OsStr::new("OPENCODE_DISABLE_PROJECT_CONFIG"), None),
        ]);
        assert_eq!(envs, expected);
    }
}
