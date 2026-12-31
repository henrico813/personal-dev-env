//! Reads the flags of `hub transcript`.

use crate::commands::invocation::Invocation;
use crate::external::cards::CardKey;
use crate::external::programs::ProgramName;
use crate::history::session_messages;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct TranscriptArgs {
    /// A session ID, such as an OpenCode ID or the path of a Pi
    /// session file
    ///
    /// The path may be relative.
    #[arg(long, value_name = "ID")]
    pub session: Option<String>,
    /// The session's program, such as pi, when its ID's shape
    /// cannot tell it
    #[arg(long, value_name = "NAME", requires = "session", value_parser = parse_program)]
    pub program: Option<ProgramName>,
    /// Print every session of this card, such as DEMO-KB-007
    #[arg(long, value_name = "KEY", conflicts_with = "session")]
    pub card: Option<CardKey>,
}

pub fn run(args: &TranscriptArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    if let Some(key) = &args.card {
        return session_messages::run_card_transcripts(&invocation.tools, key);
    }
    session_messages::run_transcript(&invocation.tools, args.session.as_deref(), args.program)
}

/// Reads `--program` as a saved program name, such as `pi`.
fn parse_program(text: &str) -> Result<ProgramName, String> {
    ProgramName::from_saved_name(text).ok_or_else(|| {
        let names = ProgramName::ALL.map(ProgramName::to_saved_name);
        format!("'{text}' is not one of {}", names.join(", "))
    })
}
