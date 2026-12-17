//! Pi's adapter. The hub cannot read Pi sessions or start Pi yet, so
//! every question gets `ProgramError::NotSupported`, which callers tell
//! apart from a session with no data.

use std::path::PathBuf;

use jiff::{Timestamp, Zoned};

use super::{
    Activity, Program, ProgramError, ProgramName, ProgramStart, Role, SessionTimes, StartRequest,
    UserMessage,
};

/// Answers questions about Pi sessions, so far all with "not supported".
pub struct PiProgram;

impl Program for PiProgram {
    fn read_context_tokens(&self, _session: &str) -> Result<Option<u64>, ProgramError> {
        refuse("read the context of")
    }

    fn read_first_reply_effort(&self, _session: &str) -> Result<Option<String>, ProgramError> {
        refuse("read the first reply effort of")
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

    fn build_start(&self, _request: &StartRequest) -> Result<ProgramStart, ProgramError> {
        refuse("start")
    }

    fn build_reopen(&self, _session: &str) -> Result<ProgramStart, ProgramError> {
        refuse("reopen")
    }

    fn can_start(&self, _role: Role) -> bool {
        false
    }
}

/// Returns Pi's refusal for `ability`, such as `read the model of`.
fn refuse<T>(ability: &'static str) -> Result<T, ProgramError> {
    Err(ProgramError::NotSupported {
        program: ProgramName::Pi,
        ability,
    })
}
