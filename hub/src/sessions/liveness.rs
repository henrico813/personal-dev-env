//! Does the work of `hub alive`, which tells whether a session still
//! works. It reads the session's program's own data, such as OpenCode's
//! database, so it sees workers and subagents that Herdr does not list.

use jiff::Zoned;

use crate::external::programs::{ProgramError, SessionRef};
use crate::shared::Outcome;
use crate::shared::{HubError, Tools};

/// Prints the message count, the newest time, the last tool, and
/// whether the session is working, finished or stopped, such as
/// `412 messages, newest 14:03:22, last tool shell, working`.
///
/// # Errors
///
/// `HubError::Program` when this machine has no such session, so a
/// mistyped ID never reads as a stopped session, and when the
/// session's program cannot read activity yet.
pub fn run_alive(
    tools: &Tools<'_>,
    session: &SessionRef,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let program = tools.programs.get(session.program);
    let Some(activity) = program.read_activity(&session.id, now)? else {
        return Err(ProgramError::NoSession {
            program: session.program,
            session: session.id.clone(),
        }
        .into());
    };
    let newest = activity.newest.to_zoned(now.time_zone().clone());
    Ok(Outcome::from_line(format!(
        "{} messages, newest {}, last tool {}, {}",
        activity.message_count,
        newest.strftime("%H:%M:%S"),
        activity.last_tool.as_deref().unwrap_or("-"),
        activity.word.as_str()
    )))
}
