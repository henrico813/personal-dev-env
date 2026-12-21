//! Holds one module per hub command. Each command module runs one
//! command and returns an `Outcome` or a `HubError`, and never
//! prints, so tests read plain values. `cli.rs` is the exception.
//! It reads the command line, and clap prints usage and errors
//! there.

pub mod alive;
pub mod ask;
pub mod at;
pub mod auto;
pub mod away;
pub mod brief;
pub mod clean;
pub mod cli;
pub mod flag;
pub mod handoff;
pub mod launch;
pub mod next;
pub mod picks;
pub mod reports;
pub mod requests;
pub mod rules;
pub mod send;
pub mod sidebar;
pub mod status;
pub mod transcript;
pub mod typed;
pub mod usage;
pub mod waiting;
pub mod week;

/// The lines a command prints on standard output when it did its
/// work. The program then exits 0.
#[derive(Debug)]
pub struct Outcome {
    pub lines: Vec<String>,
}

impl Outcome {
    pub(crate) fn from_line(text: impl Into<String>) -> Outcome {
        Outcome {
            lines: vec![text.into()],
        }
    }
}
