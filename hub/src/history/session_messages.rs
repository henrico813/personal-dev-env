//! Does the work of `hub transcript`. It prints one session's messages
//! as JSON, from any program hub reads, for `session-review`'s scripts.
//! With `--card` it prints each session of a card.

use std::path::{self, Path};

use serde::Serialize;

use super::card_history::read_card_or_refuse;
use crate::external::cards::CardKey;
use crate::external::programs::{ProgramError, ProgramName, SessionRef, Transcript};
use crate::shared::Outcome;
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
/// runs in, as one line of JSON. `program` names the session's program
/// when the ID's shape cannot tell it. Output looks like
/// `{"program":"opencode","session":"ses_0a1b","context_tokens":41200,"title":"Fix login","entries":[...],"subagents":[]}`.
///
/// # Errors
///
/// `HubError::NotDone` when no session is named and none is found.
/// `HubError::Program` when the program has no such session or its
/// data cannot be read.
pub fn run_transcript(
    tools: &Tools<'_>,
    session: Option<&str>,
    program: Option<ProgramName>,
) -> Result<Outcome, HubError> {
    let session = find_session_to_read(tools, session, program)?;
    let Some(line) = read_transcript_line(tools, &session)? else {
        return Err(HubError::Program(ProgramError::NoSession {
            program: session.program,
            session: session.id,
        }));
    };
    Ok(Outcome::from_line(line))
}

/// Prints the transcript of each session of the card, oldest first,
/// one line of JSON for each, in the form `run_transcript` prints. A
/// card outlives its sessions, so a session its program no longer has,
/// or an ID of no program's shape, is left out and named on standard
/// error. A card with no sessions prints nothing.
///
/// # Errors
///
/// `HubError::NotDone` when no card has this key. `HubError::Card`
/// when the card cannot be read, and `HubError::Program` when a
/// program's data cannot be read.
pub fn run_card_transcripts(tools: &Tools<'_>, key: &CardKey) -> Result<Outcome, HubError> {
    let note = read_card_or_refuse(tools.cards, key)?;
    let mut lines = Vec::new();
    for id in &note.sessions {
        let line = match SessionRef::from_typed_id(id) {
            Some(session) => read_transcript_line(tools, &session)?,
            None => None,
        };
        match line {
            Some(line) => lines.push(line),
            None => eprintln!("hub: left out session {id}, which no program has"),
        }
    }
    Ok(Outcome { lines })
}

/// Returns the line of JSON for one session, or `None` when its
/// program has no such session.
fn read_transcript_line(
    tools: &Tools<'_>,
    session: &SessionRef,
) -> Result<Option<String>, HubError> {
    let program = tools.programs.get(session.program);
    let Some(transcript) = program.read_transcript(&session.id)? else {
        return Ok(None);
    };
    let context_tokens = match program.read_context_tokens(&session.id) {
        Err(ProgramError::NotSupported { .. }) => None,
        tokens => tokens?,
    };
    let printed = PrintedTranscript {
        program: session.program.to_saved_name(),
        session: &session.id,
        context_tokens,
        transcript,
    };
    let line = serde_json::to_string(&printed)
        .expect("a transcript serializes, since every map in it has text keys");
    Ok(Some(line))
}

/// Returns the session `typed` names, else the session this command
/// runs in. A variable from the running program names that session.
/// Pi sets no such variable for the commands its tools run, so
/// Herdr's record of this pane names it instead.
fn find_session_to_read(
    tools: &Tools<'_>,
    typed: Option<&str>,
    program: Option<ProgramName>,
) -> Result<SessionRef, HubError> {
    if let Some(id) = typed {
        let id = make_file_path_absolute(id);
        if let Some(program) = program {
            return Ok(SessionRef { program, id });
        }
        return SessionRef::from_typed_id(&id).ok_or_else(|| {
            HubError::Usage(format!(
                "hub knows no program whose session IDs look like {id}; pass --program"
            ))
        });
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
            "Herdr knows no session that hub can read in pane {pane}; pass --session"
        ))),
    }
}

/// Returns `id` as an absolute path when it is a relative path to a
/// file, such as `./0a1b.jsonl`, since a Pi session's ID is the
/// absolute path of its file. Any other ID is returned as typed.
fn make_file_path_absolute(id: &str) -> String {
    let file = Path::new(id);
    if file.is_relative()
        && file.is_file()
        && let Ok(absolute) = path::absolute(file)
    {
        return absolute.display().to_string();
    }
    id.to_owned()
}
