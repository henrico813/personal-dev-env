//! The program layer answers the hub's questions about agent sessions,
//! and builds the arguments that start them, with one adapter per agent
//! program. Commands ask `Programs` for an adapter, by program name or
//! by the kind Herdr reports for a pane, and never read a program's own
//! files or write its arguments. The programs are OpenCode and Pi. Pi's
//! adapter reads a session's context, first-reply effort, user
//! messages, transcript and model steps, and starts hubs. It answers
//! every other question with `ProgramError::NotSupported`.

pub mod opencode;
pub mod pi;

use std::fmt;
use std::path::{Path, PathBuf};

use jiff::{Timestamp, Zoned};
use serde::Serialize;
use serde_json::Value;

use crate::external::herdr::AgentKind;

/// An agent program the hub can read sessions of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProgramName {
    OpenCode,
    Pi,
}

impl ProgramName {
    /// Every program, for a command that reads them all, such as
    /// `hub typed`. Add each new program here.
    pub const ALL: [ProgramName; 2] = [ProgramName::OpenCode, ProgramName::Pi];

    /// Returns the name saved records use, such as `opencode`.
    pub fn to_saved_name(self) -> String {
        let name = match self {
            ProgramName::OpenCode => "opencode",
            ProgramName::Pi => "pi",
        };
        name.to_owned()
    }

    /// Reads a name `to_saved_name` wrote, or gives `None` for a program
    /// this version does not know, so a newer record still loads.
    pub fn from_saved_name(text: &str) -> Option<ProgramName> {
        match text {
            "opencode" => Some(ProgramName::OpenCode),
            "pi" => Some(ProgramName::Pi),
            _ => None,
        }
    }

    /// Tells the program from a session ID alone, for records saved
    /// before they named it. OpenCode IDs start with `ses_`, and a Pi
    /// session is the absolute path of its `.jsonl` file.
    pub fn from_id_shape(id: &str) -> Option<ProgramName> {
        if id.starts_with("ses_") {
            Some(ProgramName::OpenCode)
        } else if Path::new(id).is_absolute() && id.ends_with(".jsonl") {
            Some(ProgramName::Pi)
        } else {
            None
        }
    }

    /// Returns the program Herdr reports for a pane, or `None` for one
    /// the hub has no adapter for, such as Claude Code.
    pub fn from_kind(kind: &AgentKind) -> Option<ProgramName> {
        match kind {
            AgentKind::OpenCode => Some(ProgramName::OpenCode),
            AgentKind::Pi => Some(ProgramName::Pi),
            AgentKind::Claude | AgentKind::Other(_) => None,
        }
    }
}

/// Writes the name error messages use, such as `OpenCode`.
impl fmt::Display for ProgramName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProgramName::OpenCode => formatter.write_str("OpenCode"),
            ProgramName::Pi => formatter.write_str("Pi"),
        }
    }
}

/// A session and the program it runs in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionRef {
    pub program: ProgramName,
    pub id: String,
}

impl SessionRef {
    /// Reads a session from a saved record. The saved `program` names
    /// its program, and an older record without one gets it from the
    /// ID's shape. Gives `None` for a program this version does not
    /// know.
    pub fn from_saved(id: String, program: Option<&str>) -> Option<SessionRef> {
        let program = match program {
            Some(text) => ProgramName::from_saved_name(text)?,
            None => ProgramName::from_id_shape(&id)?,
        };
        Some(SessionRef { program, id })
    }

    /// Reads a session ID the user typed, such as `hub alive`'s. An ID
    /// of no known shape counts as OpenCode's, so a mistyped ID still
    /// gets `no OpenCode session ID on this machine`.
    pub fn from_typed_id(id: &str) -> SessionRef {
        SessionRef {
            program: ProgramName::from_id_shape(id).unwrap_or(ProgramName::OpenCode),
            id: id.to_owned(),
        }
    }
}

/// The variable each program sets to the session a tool call runs in.
/// OpenCode comes first, since an OpenCode reviewer that a Pi hub starts
/// can inherit the hub's `PI_SESSION_FILE`.
const SESSION_VARIABLES: [(ProgramName, &str); 2] = [
    (ProgramName::OpenCode, "OPENCODE_SESSION_ID"),
    (ProgramName::Pi, "PI_SESSION_FILE"),
];

/// Returns the session this command runs in, from the first program
/// variable `read_env` finds set, or `None` outside every program.
pub fn find_own_session(read_env: impl Fn(&str) -> Option<String>) -> Option<SessionRef> {
    SESSION_VARIABLES
        .into_iter()
        .find_map(|(program, variable)| read_env(variable).map(|id| SessionRef { program, id }))
}

/// A program adapter call that failed, such as a session read, or a
/// model check that could not run or refused the model.
#[derive(Debug)]
pub enum ProgramError {
    /// The program's session data could not be read, or a command the
    /// adapter runs, such as `pi --list-models`, failed. Holds the reason.
    Read(String),
    /// `run_alive` asked for a session the program does not have.
    NoSession {
        program: ProgramName,
        session: String,
    },
    /// The program cannot answer yet. `ability` finishes the sentence
    /// `hub cannot ... a Pi session yet`, such as `read the activity of`.
    NotSupported {
        program: ProgramName,
        ability: &'static str,
    },
    /// The program cannot start what was asked, for the reason given,
    /// such as a model it does not list or a missing regent file.
    Refused(String),
}

impl fmt::Display for ProgramError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProgramError::Read(reason) => formatter.write_str(reason),
            ProgramError::NoSession { program, session } => {
                write!(formatter, "no {program} session {session} on this machine")
            }
            ProgramError::NotSupported { program, ability } => {
                write!(formatter, "hub cannot {ability} a {program} session yet")
            }
            ProgramError::Refused(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for ProgramError {}

/// Reads one agent program's sessions and builds its starts. Each read
/// gives `None`, or no messages, when the program has no data for the
/// session yet.
pub trait Program {
    /// Returns the session's context by its program's count, or `None`
    /// when no reply counts.
    fn read_context_tokens(&self, session: &str) -> Result<Option<u64>, ProgramError>;

    /// Returns the reasoning effort the session's first reply used.
    fn read_first_reply_effort(&self, session: &str) -> Result<Option<String>, ProgramError>;

    /// Returns the newest reply's model as `--model` takes it, such as
    /// `claude-code/claude-opus-5-5[1m]#high`. Only OpenCode answers.
    fn read_model(&self, session: &str) -> Result<Option<String>, ProgramError>;

    /// Returns what `run_alive` shows, judged at `now`.
    fn read_activity(&self, session: &str, now: &Zoned) -> Result<Option<Activity>, ProgramError>;

    /// Returns the folder the session works in.
    fn find_session_folder(&self, session: &str) -> Result<Option<PathBuf>, ProgramError>;

    /// Returns when the session started and last changed.
    fn read_session_times(&self, session: &str) -> Result<Option<SessionTimes>, ProgramError>;

    /// Returns the user messages sent at or after `since`, oldest
    /// first, without the prompt that started the session.
    fn read_user_messages_since(
        &self,
        session: &str,
        since: Timestamp,
    ) -> Result<Vec<UserMessage>, ProgramError>;

    /// Returns the user messages of every top-level session, sent at or
    /// after `since`, oldest first, without subagent sessions or each
    /// session's starting prompt.
    fn read_all_user_messages_since(
        &self,
        since: Timestamp,
    ) -> Result<Vec<UserMessage>, ProgramError>;

    /// Returns the session's messages and its subagents' model steps,
    /// or `None` when the program has no such session.
    fn read_transcript(&self, session: &str) -> Result<Option<Transcript>, ProgramError>;

    /// Returns the model steps of every session, subagents included,
    /// saved at or after `start` and before `end`, oldest first.
    fn list_steps_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<SessionStep>, ProgramError>;

    /// Returns how Herdr starts a new session for `request`.
    fn build_start(&self, request: &StartRequest) -> Result<ProgramStart, ProgramError>;

    /// Returns how Herdr reopens the saved session `session`.
    fn build_reopen(&self, session: &str) -> Result<ProgramStart, ProgramError>;

    /// Tells whether `hub` can start a session of this program in
    /// `role`. The watch asks a session to hand off only when its
    /// program can start a worker, since the ask has the session run
    /// `hub launch --successor`.
    fn can_start(&self, role: Role) -> bool;

    /// Refuses a model, such as `claude-code/claude-opus-5-5#high`, that
    /// the program cannot start, before Herdr opens a tab for it.
    fn check_model(&self, model: &str) -> Result<(), ProgramError>;
}

/// The adapters one command may ask, lent by `Tools::programs`.
#[derive(Clone, Copy)]
pub struct Programs<'a> {
    opencode: &'a dyn Program,
    pi: &'a dyn Program,
}

impl<'a> Programs<'a> {
    /// Lends `opencode` and `pi` as the adapters. Tests lend a fake
    /// OpenCode adapter.
    pub fn new(opencode: &'a dyn Program, pi: &'a dyn Program) -> Programs<'a> {
        Programs { opencode, pi }
    }

    /// Returns the adapter of the program `name`.
    pub fn get(&self, name: ProgramName) -> &'a dyn Program {
        match name {
            ProgramName::OpenCode => self.opencode,
            ProgramName::Pi => self.pi,
        }
    }

    /// Returns the adapter for a pane Herdr reports as `kind`, or
    /// `None` for a program the hub cannot read, such as Claude Code.
    pub fn find_for_kind(&self, kind: &AgentKind) -> Option<&'a dyn Program> {
        ProgramName::from_kind(kind).map(|name| self.get(name))
    }
}

/// Whether a session runs a hub or runs under one. Reviews and
/// successors start as workers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Hub,
    Worker,
}

/// The session `start_session` asks a program to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartRequest {
    /// Pi starts only hubs, and OpenCode starts hubs and workers the
    /// same way.
    pub role: Role,
    /// The model and effort as `--model` takes them, such as
    /// `claude-code/claude-opus-5-5[1m]#high`.
    pub model: String,
}

/// How Herdr starts a program in a pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramStart {
    /// Herdr's `--kind` for the program, such as `opencode`.
    pub kind: &'static str,
    /// The program's own arguments, after `--`.
    pub args: Vec<String>,
}

/// What `run_alive` shows about a session.
pub struct Activity {
    pub message_count: usize,
    pub newest: Timestamp,
    /// The newest tool the session called, or `None` before any.
    pub last_tool: Option<String>,
    pub word: ActivityWord,
}

/// When a session started and last changed, in milliseconds since
/// 1970.
pub struct SessionTimes {
    pub created_ms: i64,
    pub updated_ms: i64,
}

/// A message the program stores as the user's. It may come from the
/// hub or the watch, which type into the session's pane too.
pub struct UserMessage {
    /// The session's ID, such as `ses_0a1b2c3d4e5f`.
    pub session: String,
    pub at: Timestamp,
    pub text: String,
}

/// One session's messages in the order its program saved them, which
/// `hub transcript` prints for `session-review`'s scripts.
#[derive(Debug, Serialize)]
pub struct Transcript {
    /// The session's title, or `None` when its program saved none.
    pub title: Option<String>,
    pub entries: Vec<TranscriptEntry>,
    /// The sessions this one started, such as OpenCode's subagents.
    pub subagents: Vec<Subagent>,
}

/// One message of a transcript. `seq` orders a session's entries, and
/// `at_ms` is when the program saved the message, in milliseconds since
/// 1970.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TranscriptEntry {
    /// A message the program stores as the user's.
    User { seq: i64, at_ms: i64, text: String },
    /// One model step and the tools it called.
    Reply {
        seq: i64,
        at_ms: i64,
        #[serde(flatten)]
        usage: StepUsage,
        tools: Vec<ToolCall>,
    },
    /// The program replaced the context with a summary. Pi saves no
    /// reason.
    Compaction {
        seq: i64,
        at_ms: i64,
        reason: Option<String>,
    },
}

/// The model and tokens of one model step. A name the program did not
/// save is `?`.
#[derive(Debug, Serialize)]
pub struct StepUsage {
    /// Such as `claude-code`.
    pub provider: String,
    /// Such as `claude-opus-5-5[1m]`.
    pub model: String,
    pub tokens: TokenCounts,
}

/// The tokens of one model step. `input` counts only uncached input.
#[derive(Debug, Serialize)]
pub struct TokenCounts {
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

/// One tool call of a reply, with the text the tool returned, or none
/// before it returns.
#[derive(Debug, Serialize)]
pub struct ToolCall {
    pub name: String,
    /// The arguments as the program saved them, such as
    /// `{"command": "ls"}`.
    pub input: Value,
    /// The tool's error message when `is_error` is true.
    pub output: String,
    pub is_error: bool,
}

/// A session that another session started, with its model steps.
#[derive(Debug, Serialize)]
pub struct Subagent {
    pub id: String,
    pub title: Option<String>,
    pub replies: Vec<StepUsage>,
}

/// One model step of any session, which `hub usage` prints.
#[derive(Debug, Serialize)]
pub struct SessionStep {
    pub session: String,
    pub title: Option<String>,
    pub at_ms: i64,
    #[serde(flatten)]
    pub usage: StepUsage,
}

/// Whether a session works, finished its turn or stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityWord {
    Working,
    Finished,
    Stopped,
}

impl ActivityWord {
    /// Returns the word `run_alive` ends its line with.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ActivityWord::Working => "working",
            ActivityWord::Finished => "finished",
            ActivityWord::Stopped => "stopped",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Pi session file, at a made-up home folder.
    const PI_FILE: &str = "/tmp/pi/sessions/--tmp-demo--/2026-12-01T10-00-00-000Z_0a1b.jsonl";

    /// Records from before programs were saved name none, and a newer
    /// `hub` may save a program this one does not know. A wrong reading
    /// sends a session to another program's adapter, so an older hub's
    /// record must read as OpenCode.
    #[test]
    fn from_saved_reads_program_or_id_shape() {
        use ProgramName::{OpenCode, Pi};
        let cases = [
            ("old-opencode", "ses_demo", None, Some(OpenCode)),
            ("old-pi", PI_FILE, None, Some(Pi)),
            ("old-other-shape", "demo.jsonl", None, None),
            (
                "saved-opencode",
                "ses_demo",
                Some("opencode"),
                Some(OpenCode),
            ),
            ("saved-pi", PI_FILE, Some("pi"), Some(Pi)),
            ("saved-unknown", "/tmp/demo.jsonl", Some("zed"), None),
        ];

        for (name, id, saved, expected) in cases {
            let session = SessionRef::from_saved(id.to_owned(), saved);

            assert_eq!(session.map(|session| session.program), expected, "{name}");
        }
    }

    /// A saved name that `from_saved_name` cannot read makes `hub`
    /// drop the saved line with no error.
    #[test]
    fn from_saved_name_reads_every_saved_name() {
        for program in ProgramName::ALL {
            let saved = program.to_saved_name();

            assert_eq!(
                ProgramName::from_saved_name(&saved),
                Some(program),
                "{saved}"
            );
        }
    }

    /// A reviewer that a Pi hub starts can inherit the hub's
    /// `PI_SESSION_FILE`. Taken for the hub, it would record itself as
    /// the run's hub, so OpenCode's variable wins.
    #[test]
    fn find_own_session_asks_opencode_before_pi() {
        use ProgramName::{OpenCode, Pi};
        let opencode = ("OPENCODE_SESSION_ID", "ses_demo");
        let pi = ("PI_SESSION_FILE", PI_FILE);
        let cases = [
            ("opencode", vec![opencode], Some((OpenCode, "ses_demo"))),
            ("pi", vec![pi], Some((Pi, PI_FILE))),
            ("both", vec![pi, opencode], Some((OpenCode, "ses_demo"))),
            ("neither", Vec::new(), None),
        ];

        for (name, set, expected) in cases {
            let read_env = |wanted: &str| {
                set.iter()
                    .find(|(variable, _)| *variable == wanted)
                    .map(|(_, value)| (*value).to_owned())
            };

            let found = find_own_session(read_env);

            let expected = expected.map(|(program, id)| SessionRef {
                program,
                id: id.to_owned(),
            });
            assert_eq!(found, expected, "{name}");
        }
    }
}
