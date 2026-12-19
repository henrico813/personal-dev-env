//! Pi's adapter. It reads a session's context and first-reply effort
//! from its session file, whose path is the Pi session ID, and starts a
//! hub through the `regent` launcher. Every other question gets
//! `ProgramError::NotSupported`, which callers tell apart from a session
//! with no data.
//!
//! Pi saves a session as a tree: each entry names its parent in
//! `parentId`, and going back to an earlier entry starts a new branch.
//! The active leaf is the file's last entry, the tip of the branch the
//! next request continues.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use jiff::{Timestamp, Zoned};
use serde::Deserialize;

use super::{
    Activity, Program, ProgramError, ProgramName, ProgramStart, Role, SessionTimes, StartRequest,
    UserMessage,
};

/// Herdr's `--kind` for a Pi pane.
const HERDR_KIND: &str = "pi";

/// The exit code of `regent` when its regent copy or the Claude bridge
/// is missing. Its message names the file and the install that adds it.
const MISSING_FILE_EXIT: i32 = 3;

/// Reads Pi session files and starts Pi hubs. A file that does not
/// exist yet gives no data, like a session with no reply.
pub struct PiProgram {
    regent: PathBuf,
    pi: PathBuf,
    /// The arguments of the first `regent --pi-args` that worked, so a
    /// handoff's model check and start run it once.
    regent_pi_args: OnceLock<Vec<String>>,
}

impl PiProgram {
    /// Holds the `regent` command, which prints Pi's start arguments,
    /// and the `pi` command, which lists models.
    pub fn new(regent: PathBuf, pi: PathBuf) -> PiProgram {
        PiProgram {
            regent,
            pi,
            regent_pi_args: OnceLock::new(),
        }
    }

    /// Returns the arguments the launcher gives Pi, one a line of
    /// `regent --pi-args`, such as `-e` and the regent extension's path.
    /// A missing installed file is `ProgramError::Refused` with regent's
    /// message, and any other failure is `ProgramError::Read`.
    fn read_regent_pi_args(&self) -> Result<Vec<String>, ProgramError> {
        if let Some(args) = self.regent_pi_args.get() {
            return Ok(args.clone());
        }
        let output = Command::new(&self.regent)
            .arg("--pi-args")
            .output()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => ProgramError::Read(
                    "regent is not installed; a full pde-installer install adds it".to_owned(),
                ),
                _ => ProgramError::Read(format!("cannot run {}: {error}", self.regent.display())),
            })?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.code() == Some(MISSING_FILE_EXIT) {
            return Err(ProgramError::Refused(stderr.trim().to_owned()));
        }
        if !output.status.success() {
            return Err(ProgramError::Read(format!(
                "{} --pi-args ended with {}: {}",
                self.regent.display(),
                output.status,
                stderr.trim()
            )));
        }
        let printed = String::from_utf8_lossy(&output.stdout);
        let args = printed.lines().map(str::to_owned).collect();
        Ok(self.regent_pi_args.get_or_init(|| args).clone())
    }
}

impl Program for PiProgram {
    /// Returns the context Pi sends with its next request. The walk starts
    /// at the active leaf and goes up through each `parentId`, so replies
    /// on an abandoned branch do not count.
    /// It gives `None` when it meets a compaction before a counted reply.
    fn read_context_tokens(&self, session: &str) -> Result<Option<u64>, ProgramError> {
        let entries = read_entries(session)?;
        let by_id: HashMap<&str, &Entry> = entries
            .iter()
            .filter_map(|entry| Some((entry.id.as_deref()?, entry)))
            .collect();
        let mut next = entries.last();
        // A damaged file could link parents in a loop, so the walk
        // takes at most one step per entry.
        for _ in 0..entries.len() {
            let Some(entry) = next else {
                break;
            };
            if entry.kind == "compaction" {
                return Ok(None);
            }
            if let Some(tokens) = entry.as_reply().and_then(Message::count_context_tokens) {
                return Ok(Some(tokens));
            }
            next = entry
                .parent_id
                .as_deref()
                .and_then(|id| by_id.get(id).copied());
        }
        Ok(None)
    }

    /// Returns the thinking level of the newest `thinking_level_change`
    /// before the first reply, `default` when there is none, or `None`
    /// before any reply.
    fn read_first_reply_effort(&self, session: &str) -> Result<Option<String>, ProgramError> {
        let mut level = None;
        for entry in read_entries(session)? {
            if entry.as_reply().is_some() {
                return Ok(Some(level.unwrap_or_else(|| "default".to_owned())));
            }
            if entry.kind == "thinking_level_change" {
                level = entry.thinking_level;
            }
        }
        Ok(None)
    }

    fn read_model(&self, _session: &str) -> Result<Option<String>, ProgramError> {
        refuse("read the model of")
    }

    fn read_activity(
        &self,
        _session: &str,
        _now: &Zoned,
    ) -> Result<Option<Activity>, ProgramError> {
        refuse("read the activity of")
    }

    fn find_session_folder(&self, _session: &str) -> Result<Option<PathBuf>, ProgramError> {
        refuse("find the folder of")
    }

    fn read_session_times(&self, _session: &str) -> Result<Option<SessionTimes>, ProgramError> {
        refuse("read the times of")
    }

    fn read_user_messages_since(
        &self,
        _session: &str,
        _since: Timestamp,
    ) -> Result<Vec<UserMessage>, ProgramError> {
        refuse("read the messages of")
    }

    fn read_all_user_messages_since(
        &self,
        _since: Timestamp,
    ) -> Result<Vec<UserMessage>, ProgramError> {
        refuse("read the messages of")
    }

    /// Builds a hub's start from the launcher's arguments, then `--model`
    /// and `--thinking` from the request's model, such as
    /// `claude-bridge/claude-sonnet-5-5#medium`. A worker is refused.
    fn build_start(&self, request: &StartRequest) -> Result<ProgramStart, ProgramError> {
        if request.role == Role::Worker {
            return refuse("start");
        }
        let mut args = self.read_regent_pi_args()?;
        let (model, level) = match request.model.split_once('#') {
            Some((model, level)) => (model, Some(level)),
            None => (request.model.as_str(), None),
        };
        args.extend(["--model".to_owned(), model.to_owned()]);
        if let Some(level) = level {
            args.extend(["--thinking".to_owned(), level.to_owned()]);
        }
        Ok(ProgramStart {
            kind: HERDR_KIND,
            args,
        })
    }

    fn build_reopen(&self, _session: &str) -> Result<ProgramStart, ProgramError> {
        refuse("reopen")
    }

    fn can_start(&self, role: Role) -> bool {
        role == Role::Hub
    }

    /// Refuses a model that `pi --list-models` does not print with the
    /// launcher's arguments, which load the bridge and its models. The
    /// `#level` part is left out of the comparison.
    fn check_model(&self, model: &str) -> Result<(), ProgramError> {
        let model = model.split_once('#').map_or(model, |(name, _)| name);
        let output = Command::new(&self.pi)
            .args(self.read_regent_pi_args()?)
            .arg("--list-models")
            .output()
            .map_err(|error| {
                ProgramError::Read(format!("cannot run {}: {error}", self.pi.display()))
            })?;
        if !output.status.success() {
            return Err(ProgramError::Read(format!(
                "{} --list-models ended with {}: {}",
                self.pi.display(),
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let table = String::from_utf8_lossy(&output.stdout);
        if read_listed_models(&table)
            .iter()
            .any(|listed| listed == model)
        {
            return Ok(());
        }
        Err(ProgramError::Refused(format!(
            "pi does not list the model {model}; fix the --regent-model line in rules.md"
        )))
    }
}

/// Returns the models a `pi --list-models` table names, as
/// `provider/model`. The first line is the column header, and the first
/// two columns of each other line are the provider and the model.
fn read_listed_models(table: &str) -> Vec<String> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut columns = line.split_whitespace();
            Some(format!("{}/{}", columns.next()?, columns.next()?))
        })
        .collect()
}

/// Returns Pi's refusal for `ability`, such as `read the activity of`.
fn refuse<T>(ability: &'static str) -> Result<T, ProgramError> {
    Err(ProgramError::NotSupported {
        program: ProgramName::Pi,
        ability,
    })
}

/// One line of a Pi session file, with only the fields the reads use.
/// Each may be missing, since the header and most entry types lack
/// some.
#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "type", default)]
    kind: String,
    id: Option<String>,
    #[serde(rename = "parentId")]
    parent_id: Option<String>,
    #[serde(rename = "thinkingLevel")]
    thinking_level: Option<String>,
    message: Option<Message>,
}

impl Entry {
    /// Returns the message when this entry is a reply from the model.
    fn as_reply(&self) -> Option<&Message> {
        let message = self.message.as_ref()?;
        (self.kind == "message" && message.role == "assistant").then_some(message)
    }
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    role: String,
    usage: Option<Usage>,
    #[serde(rename = "stopReason")]
    stop_reason: Option<String>,
}

impl Message {
    /// Returns the context a reply counts for, or `None` for an `error`,
    /// `aborted` or `deferred` reply, or one that counts zero. Output counts
    /// too, since the reply joins the context of the next request.
    fn count_context_tokens(&self) -> Option<u64> {
        if matches!(
            self.stop_reason.as_deref(),
            Some("error" | "aborted" | "deferred")
        ) {
            return None;
        }
        let usage = self.usage.as_ref()?;
        let tokens = usage
            .input
            .saturating_add(usage.output)
            .saturating_add(usage.cache_read)
            .saturating_add(usage.cache_write);
        (tokens > 0).then_some(tokens)
    }
}

/// The token counts Pi saves with a reply.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Usage {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

/// Returns the session file's entries in file order, or none when the
/// file does not exist yet. A line that does not parse, such as the one
/// Pi is still writing, is skipped. The file is read as bytes, so a line
/// cut inside a character is skipped too, not a failed read.
fn read_entries(session: &str) -> Result<Vec<Entry>, ProgramError> {
    let bytes = match fs::read(session) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(ProgramError::Read(format!(
                "cannot read the Pi session {session}: {error}"
            )));
        }
    };
    Ok(bytes
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect())
}
