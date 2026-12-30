//! Does the work of `hub typed`, which prints what the user typed in
//! every top-level session on this machine since a time. A hub runs it
//! before it lists a question as waiting, since the user may have
//! answered in another hub's chat.

use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use crate::history::typed_text::read_typed_since;
use crate::shared::Outcome;
use crate::shared::{HubError, Tools};

/// Prints one line per message the user typed at or after `since`,
/// read as a time in `time_zone`, oldest first, such as
/// `2026-12-16 09:14 ses_0a1b2c3d4e5f keep it`. A message's line
/// breaks print as spaces, so each message stays one line. With no
/// message, prints `The user typed nothing since 2026-12-16 00:00.`
///
/// # Errors
///
/// `HubError::Usage` when `since` is out of range in `time_zone`, and
/// `HubError::Program` when a program's sessions cannot be read.
pub fn run_typed(
    tools: &Tools<'_>,
    since: DateTime,
    time_zone: &TimeZone,
) -> Result<Outcome, HubError> {
    let since = match since.to_zoned(time_zone.clone()) {
        Ok(since) => since,
        Err(error) => return Err(HubError::Usage(format!("--since {since}: {error}"))),
    };
    let messages = read_typed_since(&tools.programs, since.timestamp())?;
    if messages.is_empty() {
        return Ok(Outcome::from_line(format!(
            "The user typed nothing since {}.",
            since.strftime("%Y-%m-%d %H:%M")
        )));
    }
    let lines = messages
        .into_iter()
        .map(|message| {
            let at = message.at.to_zoned(time_zone.clone());
            let text = message.text.trim().lines().collect::<Vec<_>>().join(" ");
            format!(
                "{} {} {text}",
                at.strftime("%Y-%m-%d %H:%M"),
                message.session
            )
        })
        .collect();
    Ok(Outcome { lines })
}
