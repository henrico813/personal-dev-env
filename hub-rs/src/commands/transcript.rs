//! Runs `hub transcript`, which prints one session's messages as JSON,
//! from any program hub reads, for `session-review`'s scripts.

use serde::Serialize;

use super::Outcome;
use crate::external::programs::{ProgramError, ProgramName, SessionRef, Transcript};
use crate::shared::{HubError, Tools};

/// The line `hub transcript` prints.
#[derive(Serialize)]
struct PrintedTranscript<'a> {
    /// The name saved records use, such as `pi`.
    program: String,
    session: &'a str,
    /// The context by the program's own count, which `pde-context`
    /// prints.
    context_tokens: Option<u64>,
    #[serde(flatten)]
    transcript: Transcript,
}

/// Prints the transcript of `session`, or of the session this command
/// runs in, as one line of JSON, such as
/// `{"program":"opencode","session":"ses_0a1b","context_tokens":41200,"title":"Fix login","entries":[...],"subagents":[]}`.
///
/// # Errors
///
/// `HubError::NotDone` when no session is named and none is found.
/// `HubError::Program` when the program has no such session or its
/// data cannot be read.
pub fn run_transcript(tools: &Tools<'_>, session: Option<&str>) -> Result<Outcome, HubError> {
    let session = find_session_to_read(tools, session)?;
    let program = tools.programs.get(session.program);
    let Some(transcript) = program.read_transcript(&session.id)? else {
        return Err(HubError::Program(ProgramError::NoSession {
            program: session.program,
            session: session.id,
        }));
    };
    let printed = PrintedTranscript {
        program: session.program.to_saved_name(),
        session: &session.id,
        context_tokens: program.read_context_tokens(&session.id)?,
        transcript,
    };
    let line = serde_json::to_string(&printed)
        .expect("a transcript serializes, since every map in it has text keys");
    Ok(Outcome::from_line(line))
}

/// Returns the session `typed` names, else the session this command
/// runs in. A variable from the running program names that session.
/// Pi sets no such variable for the commands its tools run, so
/// Herdr's record of this pane names it instead.
fn find_session_to_read(tools: &Tools<'_>, typed: Option<&str>) -> Result<SessionRef, HubError> {
    if let Some(id) = typed {
        return Ok(SessionRef::from_typed_id(id));
    }
    if let Some(own) = tools.own_session {
        return Ok(own.clone());
    }
    let Some(pane) = tools.own_pane else {
        return Err(HubError::NotDone(
            "no session to read: pass --session, or run this in an agent session".to_owned(),
        ));
    };
    let agent = tools.herdr.get_agent(pane)?;
    match (ProgramName::from_kind(&agent.kind), agent.session_id) {
        (Some(program), Some(id)) => Ok(SessionRef { program, id }),
        _ => Err(HubError::NotDone(format!(
            "Herdr knows no OpenCode or Pi session in pane {pane}; pass --session"
        ))),
    }
}
