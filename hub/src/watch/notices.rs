//! Tells the phone which waits came in while the user is away. It sends one
//! notice, and keeps `wait-notices.json` so a wait is not sent twice while
//! it stays listed. `run_watch` runs `notify_new_waits` once a minute. The
//! file is in the hub's state folder, such as `{"away_since":
//! "2026-12-14T17:51:00+00:00", "sent": [{"id": "sq:7", "asked_at":
//! "2026-12-14T18:30:00Z"}]}`.

use std::fs;
use std::io;
use std::path::Path;

use jiff::{Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use super::phone::PhoneBackoff;
use crate::board::Hubs;
use crate::board::reading::read_board_reading;
use crate::decisions::waits::Wait;
use crate::presence::away_file::{self, SavedTime};
use crate::shared::run_folder::write_file_whole;
use crate::shared::{HubError, Tools};

/// The folder in the state folder that holds the file, beside
/// `session-waits.json`.
const FOLDER: &str = "hub";
const FILE_NAME: &str = "wait-notices.json";

/// The starts of the board read's problem lines that mean its wait
/// list may be short. A wait such a read leaves out would look ended,
/// and be sent again when it shows.
const SHORT_LIST_PROBLEMS: [&str; 5] = ["waits:", "questions:", "cards:", "requests:", "hubs:"];

/// How many waits one notice names before `+N more`.
const NAMED_WAITS: usize = 5;

/// What `wait-notices.json` holds.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct NoticeFile {
    /// The `since` of the away period the watcher last saw.
    away_since: Option<SavedTime>,
    sent: Vec<SentWait>,
}

/// One wait the phone was told of, or that was listed when an away
/// period started. A session flagged again keeps its wait ID with a
/// new `asked_at`, so both must match for the wait to count as sent.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct SentWait {
    id: String,
    asked_at: Option<Timestamp>,
}

impl SentWait {
    fn from_wait(wait: &Wait) -> Self {
        SentWait {
            id: wait.id.clone(),
            asked_at: wait.asked_at,
        }
    }
}

/// The title and message of one phone notice.
#[derive(Debug, PartialEq)]
struct Notice {
    title: String,
    message: String,
}

/// Sends one notice naming each wait not yet sent, while the user is
/// away, then records the waits in `wait-notices.json`. It sends
/// nothing while the user is here. At the start of an away period, or
/// when the file is missing, it records the waits listed then and sends
/// nothing.
///
/// # Errors
///
/// `HubError::File` when the file cannot be read or written, the board
/// read's error, and `HubError::NotDone` when the notifier fails. A
/// held-back or failed send records nothing, so a later minute sends it.
pub(crate) fn notify_new_waits(
    tools: &Tools<'_>,
    runs_folder: &Path,
    notifier: &Path,
    backoff: &mut PhoneBackoff,
    now: &Zoned,
) -> Result<(), HubError> {
    let Some(away_since) = away_file::read_away(tools.state_folder).state.since else {
        return Ok(());
    };
    let reading = read_board_reading(tools, &Hubs::Live(runs_folder.to_owned()), now.time_zone())?;
    let list_is_short = reading.problems.iter().any(|problem| {
        SHORT_LIST_PROBLEMS
            .iter()
            .any(|start| problem.starts_with(start))
    });
    if list_is_short {
        return Ok(());
    }
    let path = tools.state_folder.join(FOLDER).join(FILE_NAME);
    let saved = read_notice_file(&path)?;
    let (file, notice) = plan_notice(saved, &away_since, &reading.waits);
    if let Some(notice) = notice {
        let sent = backoff
            .send(notifier, &notice.title, &notice.message, now.timestamp())
            .map_err(HubError::NotDone)?;
        if !sent {
            return Ok(());
        }
    }
    write_notice_file(&path, &file)
}

/// Returns the file as it is after this minute, and the notice to send
/// before the file is written. With no saved file, or a saved file from
/// another away period, it records every wait in `waits` and gives no
/// notice. `waits` must be a whole wait list, since the file keeps only
/// the waits it lists.
fn plan_notice(
    saved: Option<NoticeFile>,
    away_since: &SavedTime,
    waits: &[Wait],
) -> (NoticeFile, Option<Notice>) {
    let same_period = saved
        .as_ref()
        .is_some_and(|file| file.away_since.as_ref() == Some(away_since));
    let mut file = saved.unwrap_or_default();
    let new_waits: Vec<&Wait> = waits
        .iter()
        .filter(|wait| !file.sent.contains(&SentWait::from_wait(wait)))
        .collect();
    let notice = (same_period && !new_waits.is_empty()).then(|| format_notice(&new_waits));
    file.away_since = Some(away_since.clone());
    // A wait that left the list is dropped, so it is news again when it
    // comes back, as a card that stalls a second time does.
    file.sent = waits.iter().map(SentWait::from_wait).collect();
    (file, notice)
}

/// Returns a notice such as `2 new waits` with the message
/// `docs-fix needs the API key; DEMO-12 Deploy tonight?`.
fn format_notice(new_waits: &[&Wait]) -> Notice {
    let title = match new_waits.len() {
        1 => "1 new wait".to_owned(),
        count => format!("{count} new waits"),
    };
    let mut parts: Vec<String> = new_waits
        .iter()
        .take(NAMED_WAITS)
        .map(|wait| describe_wait(wait))
        .collect();
    let more = new_waits.len().saturating_sub(NAMED_WAITS);
    if more > 0 {
        parts.push(format!("+{more} more"));
    }
    Notice {
        title,
        message: parts.join("; "),
    }
}

/// Returns the wait's session or card, then its text.
fn describe_wait(wait: &Wait) -> String {
    match (&wait.session, &wait.card) {
        (Some(session), _) => format!("{session} {}", wait.text),
        (None, Some(card)) => format!("{} {}", card.as_str(), wait.text),
        (None, None) => wait.text.clone(),
    }
}

/// Returns the saved file, or `None` when there is none yet.
fn read_notice_file(path: &Path) -> Result<Option<NoticeFile>, HubError> {
    let to_file_error = |source: io::Error| HubError::File {
        path: path.to_owned(),
        source,
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(to_file_error(error)),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| to_file_error(error.into()))
}

fn write_notice_file(path: &Path, file: &NoticeFile) -> Result<(), HubError> {
    let text = serde_json::to_string(file).map_err(|error| HubError::File {
        path: path.to_owned(),
        source: error.into(),
    })?;
    write_file_whole(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decisions::waits::WaitKind;

    /// The start of the away period the tests share.
    fn make_away_since() -> SavedTime {
        SavedTime::try_from("2026-12-14T17:51:00+00:00".to_owned()).unwrap()
    }

    /// A flag wait of the session `session`, which `hub flag` saves.
    fn make_flag_wait(session: &str) -> Wait {
        Wait {
            id: format!("flag:{session}"),
            kind: WaitKind::Tab,
            number: None,
            text: "needs the API key".to_owned(),
            card: None,
            session: Some(session.to_owned()),
            asked_at: None,
            answer_with: format!("go {session}"),
        }
    }

    /// A wait that comes back is news again. A card that stalls a
    /// second time, or a session flagged again, keeps its wait ID, and
    /// the phone must still hear of it.
    #[test]
    fn plan_notice_sends_returning_wait_again() {
        let away_since = make_away_since();
        let first = make_flag_wait("docs-fix");
        let flagged_again = Wait {
            asked_at: Some("2026-12-14T18:30:00Z".parse().unwrap()),
            ..make_flag_wait("docs-fix")
        };
        let cases = [
            ("left-and-came-back", vec![], first.clone()),
            ("flagged-again", vec![first.clone()], flagged_again),
        ];

        for (case_name, between, back) in cases {
            let (file, _) = plan_notice(None, &away_since, std::slice::from_ref(&first));
            let (file, _) = plan_notice(Some(file), &away_since, &between);
            let (_, notice) = plan_notice(Some(file), &away_since, &[back]);

            let title = notice.map(|notice| notice.title);
            assert_eq!(title.as_deref(), Some("1 new wait"), "{case_name}");
        }
    }

    /// The user saw every wait listed before they went away. A new
    /// away period must record them as sent with no notice, or the
    /// phone hears of old waits.
    #[test]
    fn plan_notice_skips_new_away_period_waits() {
        let earlier = SavedTime::try_from("2026-12-13T09:00:00+00:00".to_owned()).unwrap();
        let (file, _) = plan_notice(None, &earlier, &[]);
        let waits = [make_flag_wait("docs-fix")];

        let (file, notice) = plan_notice(Some(file), &make_away_since(), &waits);

        assert_eq!(notice, None);
        assert_eq!(file.away_since, Some(make_away_since()));
    }
}
