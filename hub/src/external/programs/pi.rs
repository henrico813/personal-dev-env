//! Pi's adapter. It reads a session's context, first-reply effort, user
//! messages, transcript and model steps from its session file, whose
//! path is the Pi session ID, and starts a hub through the `regent`
//! launcher. Every other question gets `ProgramError::NotSupported`,
//! which callers tell apart from a session with no data.
//!
//! Pi saves a session as a tree: each entry names its parent in
//! `parentId`, and going back to an earlier entry starts a new branch.
//! The active leaf is the file's last entry, the tip of the branch the
//! next request continues.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::SystemTime;

use jiff::{Timestamp, Zoned};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::{
    Activity, Program, ProgramError, ProgramName, ProgramStart, Role, SessionStep, SessionTimes,
    StartRequest, StepUsage, TokenCounts, ToolCall, Transcript, TranscriptEntry, UserMessage,
};

/// Pi, whose session ID is the absolute path of its `.jsonl` file.
pub const PROGRAM: ProgramName = ProgramName {
    saved_name: "pi",
    display_name: "Pi",
    herdr_kind: "pi",
    session_variable: "PI_SESSION_FILE",
    has_id_shape: is_pi_session_file,
};

/// The exit code of `regent` when its regent copy or the Claude bridge
/// is missing. Its message names the file and the install that adds it.
const MISSING_FILE_EXIT: i32 = 3;

/// Reads Pi session files and starts Pi hubs. A file that does not
/// exist yet gives no data, like a session with no reply.
pub struct PiProgram {
    regent: PathBuf,
    pi: PathBuf,
    /// Pi's sessions folder, `~/.pi/agent/sessions`, with one folder of
    /// session files for each working folder.
    sessions: PathBuf,
    /// The arguments of the first `regent --pi-args` that worked, so a
    /// handoff's model check and start run it once.
    regent_pi_args: OnceLock<Vec<String>>,
}

impl PiProgram {
    /// Holds the `regent` command, which prints Pi's start arguments,
    /// the `pi` command, which lists models, and Pi's sessions folder.
    pub fn new(regent: PathBuf, pi: PathBuf, sessions: PathBuf) -> PiProgram {
        PiProgram {
            regent,
            pi,
            sessions,
            regent_pi_args: OnceLock::new(),
        }
    }

    /// Runs `regent` and `pi` from `PATH` and reads the sessions Pi
    /// keeps under `home`, `.pi/agent/sessions`.
    pub fn from_home(home: &Path) -> PiProgram {
        PiProgram::new(
            PathBuf::from("regent"),
            PathBuf::from("pi"),
            home.join(".pi/agent/sessions"),
        )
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

/// Tells whether `id` has the shape of a Pi session ID.
fn is_pi_session_file(id: &str) -> bool {
    Path::new(id).is_absolute() && id.ends_with(".jsonl")
}

impl Program for PiProgram {
    fn name(&self) -> ProgramName {
        PROGRAM
    }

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
        session: &str,
        since: Timestamp,
    ) -> Result<Vec<UserMessage>, ProgramError> {
        Ok(list_user_messages(session, &read_entries(session)?, since))
    }

    /// Reads each session file that changed at or after `since`. Pi has
    /// no subagent sessions, so every file counts.
    fn read_all_user_messages_since(
        &self,
        since: Timestamp,
    ) -> Result<Vec<UserMessage>, ProgramError> {
        let mut messages = Vec::new();
        for file in list_session_files(&self.sessions, since)? {
            let session = file.display().to_string();
            messages.extend(list_user_messages(
                &session,
                &read_entries(&session)?,
                since,
            ));
        }
        messages.sort_by_key(|message| message.at);
        Ok(messages)
    }

    /// Reads every entry in file order, abandoned branches included,
    /// since their replies cost tokens too. `seq` counts the lines that
    /// parse, from 1. A tool call's output is the text of the
    /// `toolResult` message that names the call's ID.
    fn read_transcript(&self, session: &str) -> Result<Option<Transcript>, ProgramError> {
        if !Path::new(session).is_file() {
            return Ok(None);
        }
        let entries = read_entries(session)?;
        let results: HashMap<&str, &Message> = entries
            .iter()
            .filter_map(|entry| {
                let message = entry.message.as_ref()?;
                Some((message.tool_call_id.as_deref()?, message))
            })
            .collect();
        let mut transcript = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let seq = index as i64 + 1;
            let at_ms = entry.timestamp.map_or(0, |at| at.as_millisecond());
            if entry.kind == "compaction" {
                transcript.push(TranscriptEntry::Compaction {
                    seq,
                    at_ms,
                    reason: None,
                });
            } else if let Some(message) = entry.as_user_message() {
                transcript.push(TranscriptEntry::User {
                    seq,
                    at_ms,
                    text: message.join_text(),
                });
            } else if let Some(message) = entry.as_reply() {
                transcript.push(TranscriptEntry::Reply {
                    seq,
                    at_ms,
                    usage: message.read_step_usage(),
                    tools: message.list_tool_calls(&results),
                });
            }
        }
        Ok(Some(Transcript {
            title: find_title(&entries),
            entries: transcript,
            subagents: Vec::new(),
        }))
    }

    /// Reads each session file that changed at or after `start`. A
    /// forked file starts with copies of its parent's entries, which
    /// keep their old times, so entries older than the fork are skipped.
    fn list_steps_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<SessionStep>, ProgramError> {
        let mut steps = Vec::new();
        for file in list_session_files(&self.sessions, start)? {
            let session = file.display().to_string();
            let entries = read_entries(&session)?;
            let title = find_title(&entries);
            let forked_at = find_fork_time(&entries);
            for entry in &entries {
                let (Some(at), Some(reply)) = (entry.timestamp, entry.as_reply()) else {
                    continue;
                };
                let copied = forked_at.is_some_and(|forked_at| at < forked_at);
                if at >= start && at < end && !copied {
                    steps.push(SessionStep {
                        session: session.clone(),
                        title: title.clone(),
                        at_ms: at.as_millisecond(),
                        usage: reply.read_step_usage(),
                    });
                }
            }
        }
        steps.sort_by_key(|step| step.at_ms);
        Ok(steps)
    }

    /// Builds a hub's start from the launcher's arguments, then `--model`
    /// and `--thinking` from the request's model, such as
    /// `claude-bridge/claude-sonnet-5-5#medium`, then `--name` with the
    /// request's title. A worker is refused.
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
        args.extend(["--name".to_owned(), request.title.clone()]);
        Ok(ProgramStart {
            kind: PROGRAM.herdr_kind,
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
            "pi does not list the model {model}; run hub rules propose with a --regent-model rule that names a model pi lists"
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
        program: PROGRAM,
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
    #[serde(default, deserialize_with = "parse_timestamp_or_none")]
    timestamp: Option<Timestamp>,
    /// The session's name, in a `session_info` entry.
    name: Option<String>,
    /// The session file this one was forked from, in the header entry.
    #[serde(rename = "parentSession")]
    parent_session: Option<String>,
    message: Option<Message>,
}

impl Entry {
    /// Returns the message when this entry is a reply from the model.
    fn as_reply(&self) -> Option<&Message> {
        let message = self.message.as_ref()?;
        (self.kind == "message" && message.role == "assistant").then_some(message)
    }

    /// Returns the message when this entry is one the user sent.
    fn as_user_message(&self) -> Option<&Message> {
        let message = self.message.as_ref()?;
        (self.kind == "message" && message.role == "user").then_some(message)
    }
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    role: String,
    usage: Option<Usage>,
    #[serde(rename = "stopReason")]
    stop_reason: Option<String>,
    /// A list of parts, such as text and tool calls, or one string.
    #[serde(default)]
    content: Value,
    provider: Option<String>,
    model: Option<String>,
    /// The tool call a `toolResult` message answers.
    #[serde(rename = "toolCallId")]
    tool_call_id: Option<String>,
    /// Whether the tool of a `toolResult` message failed.
    #[serde(rename = "isError", default)]
    is_error: bool,
}

impl Message {
    /// Returns the reply's model and tokens. Pi counts reasoning as
    /// output, so reasoning is 0.
    fn read_step_usage(&self) -> StepUsage {
        let usage = self.usage.clone().unwrap_or_default();
        StepUsage {
            provider: self.provider.clone().unwrap_or_else(|| "?".to_owned()),
            model: self.model.clone().unwrap_or_else(|| "?".to_owned()),
            tokens: TokenCounts {
                input: usage.input,
                output: usage.output,
                reasoning: 0,
                cache_read: usage.cache_read,
                cache_write: usage.cache_write,
            },
        }
    }

    /// Returns the reply's tool calls, each with its output from the
    /// `toolResult` message in `results` that has the call's ID.
    fn list_tool_calls(&self, results: &HashMap<&str, &Message>) -> Vec<ToolCall> {
        let Some(parts) = self.content.as_array() else {
            return Vec::new();
        };
        parts
            .iter()
            .filter(|part| part["type"] == "toolCall")
            .map(|part| {
                let result = part["id"].as_str().and_then(|id| results.get(id));
                ToolCall {
                    name: part["name"].as_str().unwrap_or("?").to_owned(),
                    input: part["arguments"].clone(),
                    output: result.map(|result| result.join_text()).unwrap_or_default(),
                    is_error: result.is_some_and(|result| result.is_error),
                }
            })
            .collect()
    }

    /// Returns the text parts joined by line breaks, or the whole text
    /// when Pi saved the content as one string.
    fn join_text(&self) -> String {
        match &self.content {
            Value::String(text) => text.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        }
    }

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
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Usage {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

/// Returns the name of the newest `session_info` entry that has one.
fn find_title(entries: &[Entry]) -> Option<String> {
    entries
        .iter()
        .rev()
        .filter(|entry| entry.kind == "session_info")
        .find_map(|entry| entry.name.clone())
}

/// Returns the session's user messages saved at or after `since`,
/// oldest first, without the first one, the prompt that started it.
fn list_user_messages(session: &str, entries: &[Entry], since: Timestamp) -> Vec<UserMessage> {
    entries
        .iter()
        .filter_map(|entry| Some((entry.timestamp, entry.as_user_message()?)))
        .skip(1)
        .filter_map(|(at, message)| Some((at?, message)))
        .filter(|(at, _)| *at >= since)
        .map(|(at, message)| UserMessage {
            session: session.to_owned(),
            at,
            text: message.join_text(),
        })
        .collect()
}

/// Returns the session files one folder below `sessions` that changed
/// at or after `since`, since an older file holds no newer message. A
/// missing folder gives none.
fn list_session_files(sessions: &Path, since: Timestamp) -> Result<Vec<PathBuf>, ProgramError> {
    let read_failed = |error: io::Error| {
        ProgramError::Read(format!(
            "cannot read the Pi sessions folder {}: {error}",
            sessions.display()
        ))
    };
    let folders = match fs::read_dir(sessions) {
        Ok(folders) => folders,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(read_failed(error)),
    };
    let since = SystemTime::from(since);
    let mut files = Vec::new();
    for folder in folders {
        let folder = folder.map_err(read_failed)?.path();
        if !folder.is_dir() {
            continue;
        }
        for file in fs::read_dir(&folder).map_err(read_failed)? {
            let file = file.map_err(read_failed)?.path();
            if file.extension() != Some(OsStr::new("jsonl")) {
                continue;
            }
            let changed = fs::metadata(&file).and_then(|metadata| metadata.modified());
            if changed.ok().is_none_or(|changed| changed >= since) {
                files.push(file);
            }
        }
    }
    Ok(files)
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

/// Returns when a forked session was made, from its header entry, or
/// `None` for a session that is not a fork.
fn find_fork_time(entries: &[Entry]) -> Option<Timestamp> {
    let header = entries.first()?;
    (header.kind == "session" && header.parent_session.is_some())
        .then_some(header.timestamp)
        .flatten()
}

/// Reads an entry's time, or none when the time does not parse, so a
/// bad time loses only the time and not the whole entry.
fn parse_timestamp_or_none<'de, D>(deserializer: D) -> Result<Option<Timestamp>, D::Error>
where
    D: Deserializer<'de>,
{
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.and_then(|text| text.parse().ok()))
}
