//! Finds what the user typed into agent sessions. Hubs and the watch
//! type into sessions too, and the program stores their text as the
//! user's, so `is_typed_by_user` tells the two apart for every caller.

use std::sync::LazyLock;

use jiff::Timestamp;
use regex::Regex;

use crate::external::programs::{ProgramError, ProgramName, Programs, UserMessage};
use crate::shared::messages::SEND_PREFIX;
use crate::watch::PROD_PREFIX;

/// How hubs and the watch started their messages before `SEND_PREFIX`,
/// such as `From the hub: ...`, `From auto-hub-6. ...` or `Your
/// context is about 168k. ...`. Older sessions still hold them.
static OLD_AGENT_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:From (?:the hub|\S+-hub-\d+)\b|Your context is about )").unwrap()
});

/// Tells whether a stored user message holds the user's own words,
/// and not a hub's message, a watch prod or their older forms. A
/// blank message is not the user's.
pub(crate) fn is_typed_by_user(text: &str) -> bool {
    !text.trim().is_empty()
        && !text.starts_with(SEND_PREFIX)
        && !text.starts_with(PROD_PREFIX)
        && !OLD_AGENT_TEXT.is_match(text)
}

/// Returns the user's own messages in every top-level session on this
/// machine, sent at or after `since`, oldest first. A program that
/// cannot read sessions yet, such as Pi, adds none.
///
/// # Errors
///
/// The first read that fails for another reason.
pub(crate) fn read_typed_since(
    programs: &Programs<'_>,
    since: Timestamp,
) -> Result<Vec<UserMessage>, ProgramError> {
    let mut typed = Vec::new();
    for name in [ProgramName::OpenCode, ProgramName::Pi] {
        match programs.get(name).read_all_user_messages_since(since) {
            Ok(messages) => typed.extend(
                messages
                    .into_iter()
                    .filter(|message| is_typed_by_user(&message.text)),
            ),
            Err(ProgramError::NotSupported { .. }) => continue,
            Err(error) => return Err(error),
        }
    }
    // A stable sort keeps each program's own order for equal times.
    typed.sort_by_key(|message| message.at);
    Ok(typed)
}
