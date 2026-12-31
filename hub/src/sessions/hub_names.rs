//! Reads hub names, such as `kanban-hub-13`. It also writes the name
//! of an old hub's session review, such as `review-kanban-hub-16`.
//! Read `is_hub_name` first, since every other check here builds on
//! it.

use std::collections::BTreeSet;

/// The review session that `start_review` starts for an old hub gets
/// a name starting with this, so `review-kanban-hub-16` is not a hub.
const REVIEW_PREFIX: &str = "review-";
/// The word before `-hub-` in an auto run's hub, as in `auto-hub-13`.
const AUTO_HUB_WORD: &str = "auto";
/// The word before `-hub-` in the name of each hub the user works the
/// kanban board with.
const KANBAN_HUB_WORD: &str = "kanban";

/// Tells whether a name belongs to a hub, such as `kanban-hub-13`.
pub(crate) fn is_hub_name(name: &str) -> bool {
    !name.starts_with(REVIEW_PREFIX)
        && name.rsplit_once("-hub-").is_some_and(|(_, number)| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// Returns `review-<old>`, cut to the 32 characters Herdr allows.
pub(crate) fn name_reviewer(old: &str) -> String {
    format!("{REVIEW_PREFIX}{old}").chars().take(32).collect()
}

/// Tells whether `name`, whose session ID is `live_session`, is a hub
/// older than `own` that no `handoff` event named, such as
/// `kanban-hub-3` left open when the user started `kanban-hub-4` by
/// hand. Only hubs of the same run count, which share the word before
/// `-hub-`. A running session is named once a `handoff` event recorded
/// its ID in `handed_off_sessions`, so one whose name an older hub
/// once had still counts.
pub(crate) fn is_unadopted_hub(
    own: &str,
    name: &str,
    live_session: Option<&str>,
    handed_off_sessions: &BTreeSet<String>,
) -> bool {
    let (Some((own_word, own_number)), Some((word, number))) =
        (split_hub_name(own), split_hub_name(name))
    else {
        return false;
    };
    let handed_off = live_session.is_some_and(|session| handed_off_sessions.contains(session));
    word == own_word && number < own_number && !handed_off
}

/// Tells whether `run_adopt`, run by `own`, may take over `name`, an
/// unadopted hub, or an auto run's hub, such as `auto-hub-13`, that no
/// `handoff` event named. An auto hub hands off to no one, so the front
/// hub adopts it once its run is over, and lifecycle rule 6 in
/// `lifecycle.rs` can close it. The check is by the session ID
/// `live_session`, so a hub that reuses a name an adopted hub once had
/// stays adoptable itself.
pub(crate) fn can_adopt_hub(
    own: &str,
    name: &str,
    live_session: &str,
    handed_off_sessions: &BTreeSet<String>,
) -> bool {
    is_unadopted_hub(own, name, Some(live_session), handed_off_sessions)
        || (is_auto_hub(name) && name != own && !handed_off_sessions.contains(live_session))
}

/// Tells whether `name` is an auto run's hub, such as `auto-hub-13`.
pub(crate) fn is_auto_hub(name: &str) -> bool {
    split_hub_name(name).is_some_and(|(word, _)| word == AUTO_HUB_WORD)
}

/// Returns 13 for `kanban-hub-13`, and `None` for any other kind of hub
/// or name.
pub(crate) fn parse_kanban_hub_number(name: &str) -> Option<u64> {
    split_hub_name(name)
        .filter(|(word, _)| *word == KANBAN_HUB_WORD)
        .map(|(_, number)| number)
}

/// Returns 24 for `auto-hub-24`, an auto run's hub, which carries its
/// run's number, and `None` for any other kind of hub or name.
pub(crate) fn parse_auto_hub_number(name: &str) -> Option<u64> {
    split_hub_name(name)
        .filter(|(word, _)| *word == AUTO_HUB_WORD)
        .map(|(_, number)| number)
}

/// Splits a hub name such as `kanban-hub-13` into `kanban` and 13.
fn split_hub_name(name: &str) -> Option<(&str, u64)> {
    if !is_hub_name(name) {
        return None;
    }
    let (word, number) = name.rsplit_once("-hub-")?;
    Some((word, number.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hubs are found by name alone, with hand-written matching in place
    /// of a regex. A worker whose name only contains `-hub-`, if mistaken
    /// for a hub, would be moved to the top by `gather`, shown by `go`
    /// and kept open by `run_status` as another hub.
    #[test]
    fn is_hub_name_rejects_workers_and_reviews() {
        let cases = [
            ("hub", "kanban-hub-13", true),
            ("no-number", "kanban-hub-", false),
            ("text-after-number", "kanban-hub-13-notes", false),
            ("worker", "demo-kb-001-impl", false),
            ("old-hub-review", "review-kanban-hub-16", false),
        ];

        for (case_name, name, expected) in cases {
            assert_eq!(is_hub_name(name), expected, "{case_name}");
        }
    }

    /// `run_next` and `run_status` tell the hub to adopt each hub this
    /// returns, and an adopted hub gets closed and reviewed. A wrong
    /// match would close the hub that properly handed off, a newer hub,
    /// another run's hub or a running review.
    #[test]
    fn is_unadopted_hub_matches_older_unnamed_hubs() {
        let handed_off_sessions = BTreeSet::from(["ses_kanban-hub-2".to_owned()]);
        let cases = [
            (
                "older-same-run",
                "kanban-hub-3",
                Some("ses_kanban-hub-3"),
                true,
            ),
            (
                "handed-off",
                "kanban-hub-2",
                Some("ses_kanban-hub-2"),
                false,
            ),
            ("other-run", "auto-hub-3", Some("ses_auto-hub-3"), false),
            ("newer", "kanban-hub-5", Some("ses_kanban-hub-5"), false),
            ("review", "review-kanban-hub-3", None, false),
        ];

        for (case_name, name, live_session, expected) in cases {
            let unadopted =
                is_unadopted_hub("kanban-hub-4", name, live_session, &handed_off_sessions);

            assert_eq!(unadopted, expected, "{case_name}");
        }
    }

    /// The front hub adopts an auto hub once its run is over, since an
    /// auto hub hands off to no one and would stay open for good. A
    /// wrong match would adopt the running hub itself or adopt one
    /// hub twice, which starts a second review of it. A running session
    /// that only reuses the name of an adopted hub stays adoptable,
    /// because the already-adopted one is told apart by session ID.
    #[test]
    fn can_adopt_hub_accepts_auto_hubs_once() {
        let handed_off_sessions = BTreeSet::from(["ses_auto-hub-2".to_owned()]);
        let cases = [
            (
                "auto-hub",
                "kanban-hub-4",
                "auto-hub-3",
                "ses_auto-hub-3",
                true,
            ),
            (
                "auto-hub-adopted",
                "kanban-hub-4",
                "auto-hub-2",
                "ses_auto-hub-2",
                false,
            ),
            (
                "own-auto-hub",
                "auto-hub-3",
                "auto-hub-3",
                "ses_auto-hub-3",
                false,
            ),
            (
                "unadopted-hub",
                "kanban-hub-4",
                "kanban-hub-3",
                "ses_kanban-hub-3",
                true,
            ),
            (
                "reused-name",
                "kanban-hub-4",
                "auto-hub-2",
                "ses_new-hub-27",
                true,
            ),
        ];

        for (case_name, own, name, live_session, expected) in cases {
            let adoptable = can_adopt_hub(own, name, live_session, &handed_off_sessions);

            assert_eq!(adoptable, expected, "{case_name}");
        }
    }
}
