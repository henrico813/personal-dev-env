//! The program layer answers the hub's questions about agent sessions,
//! and builds the arguments that start them, with one adapter per agent
//! program. Commands ask `Programs` for an adapter, by program name or
//! by the kind Herdr reports for a pane, and never read a program's own
//! files or write its arguments. OpenCode is the only program so far.

pub mod opencode;

use std::fmt;
use std::path::PathBuf;

use jiff::{Timestamp, Zoned};

use crate::external::herdr::AgentKind;

/// An agent program the hub can read sessions of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramName {
    OpenCode,
}

/// Writes the name error messages use, such as `OpenCode`.
impl fmt::Display for ProgramName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProgramName::OpenCode => formatter.write_str("OpenCode"),
        }
    }
}

/// A session read that failed.
#[derive(Debug)]
pub enum ProgramError {
    /// The program's session data could not be read, for the reason
    /// given.
    Read(String),
    /// `run_alive` asked for a session the program does not have.
    NoSession {
        program: ProgramName,
        session: String,
    },
}

impl fmt::Display for ProgramError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProgramError::Read(reason) => formatter.write_str(reason),
            ProgramError::NoSession { program, session } => {
                write!(formatter, "no {program} session {session} on this machine")
            }
        }
    }
}

impl std::error::Error for ProgramError {}

/// Reads one agent program's sessions and builds its starts. Each read
/// gives `None`, or no messages, when the program has no data for the
/// session yet.
pub trait Program {
    /// Returns the context the session's newest trusted step sent.
    fn read_context_tokens(&self, session: &str) -> Result<Option<u64>, ProgramError>;

    /// Returns the reasoning effort the session's first reply used.
    fn read_first_reply_effort(&self, session: &str) -> Result<Option<String>, ProgramError>;

    /// Returns the newest reply's model and effort as `--model` takes
    /// them, such as `claude-code/claude-opus-5-5[1m]#high`.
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

    /// Returns how Herdr starts a new session for `request`.
    fn build_start(&self, request: &StartRequest) -> Result<ProgramStart, ProgramError>;

    /// Returns how Herdr reopens the saved session `session`.
    fn build_reopen(&self, session: &str) -> Result<ProgramStart, ProgramError>;

    /// Tells whether `hub` can start a session of this program in
    /// `role`. The watch asks a session to hand off only when its
    /// program can start a worker, since the ask has the session run
    /// `hub launch --successor`.
    fn can_start(&self, role: Role) -> bool;
}

/// The adapters one command may ask, lent by `Tools::programs`.
pub struct Programs<'a> {
    opencode: &'a dyn Program,
}

impl<'a> Programs<'a> {
    /// Lends `opencode` as the OpenCode adapter. Tests lend a fake.
    pub fn new(opencode: &'a dyn Program) -> Programs<'a> {
        Programs { opencode }
    }

    /// Returns the adapter of the program `name`.
    pub fn get(&self, name: ProgramName) -> &'a dyn Program {
        match name {
            ProgramName::OpenCode => self.opencode,
        }
    }

    /// Returns the adapter for a pane Herdr reports as `kind`, or
    /// `None` for a program the hub cannot read, such as Claude Code.
    pub fn find_for_kind(&self, kind: &AgentKind) -> Option<&'a dyn Program> {
        match kind {
            AgentKind::OpenCode => Some(self.get(ProgramName::OpenCode)),
            AgentKind::Claude | AgentKind::Other(_) => None,
        }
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
    /// No adapter reads `role` yet, since OpenCode starts hubs and
    /// workers the same way.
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
    pub at: Timestamp,
    pub text: String,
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
