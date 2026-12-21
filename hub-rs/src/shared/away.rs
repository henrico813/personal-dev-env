//! Keeps the away state in `away.json`, one file per PC that every
//! hub reads; read `read_away` first. Only `commands/away.rs` writes
//! it, through `start_away` and `stop_away`, and `board/away.rs` is
//! the board's "since you left" block, not this.

use std::fs;
use std::io;
use std::path::Path;

use jiff::{SignedDuration, Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use crate::shared::HubError;
use crate::shared::run_folder::{FileLock, take_file_lock, write_file_whole};

/// How many ended periods the file keeps, so a later count of time
/// away can read them.
pub(crate) const MAX_PERIODS: usize = 60;

const AWAY_FILE: &str = "away.json";

/// Each writer holds this lock from its read to its rename, so two
/// hubs never drop each other's change.
const AWAY_LOCK: &str = "away.json.lock";

/// A time as a state file holds it, such as
/// `2026-12-14T17:51:00-05:00`. It keeps the saved text beside the
/// parsed time, since `hub status` compares the text and
/// `hub board --json` prints it unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct SavedTime {
    text: String,
    at: Timestamp,
}

impl SavedTime {
    /// Returns `now` cut to whole seconds and written with its own
    /// offset.
    pub(crate) fn from_now(now: &Zoned) -> SavedTime {
        let fraction = SignedDuration::from_nanos(i64::from(now.subsec_nanosecond()));
        SavedTime {
            text: now.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(),
            at: now.timestamp() - fraction,
        }
    }
}

/// Refuses a text with no offset, so a file that holds one reads as
/// unreadable.
impl TryFrom<String> for SavedTime {
    type Error = jiff::Error;

    fn try_from(text: String) -> Result<SavedTime, jiff::Error> {
        let at = text.parse()?;
        Ok(SavedTime { text, at })
    }
}

impl From<SavedTime> for String {
    fn from(time: SavedTime) -> String {
        time.text
    }
}

/// The away state. `since` alone says whether the user is away, so
/// the user cannot be away and here at once.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct AwayState {
    /// When the user went away, or `None` while the user is here.
    pub since: Option<SavedTime>,
    /// The Herdr name of the session that last ran `hub away`.
    pub set_by: Option<String>,
    /// The ended periods, newest first, at most `MAX_PERIODS`.
    #[serde(default)]
    pub periods: Vec<AwayPeriod>,
}

/// One ended away period. The open period is never in `periods`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct AwayPeriod {
    pub from: SavedTime,
    pub to: SavedTime,
}

/// What `read_away` found.
#[derive(Debug, Default)]
pub(crate) struct AwayRead {
    pub state: AwayState,
    /// The problem line for `hub status` when the file could not be
    /// read, such as `away: away.json could not be read, so the user
    /// counts as here` and the reason.
    pub problem: Option<String>,
}

/// Reads the away state and never fails, so no command stops on this
/// file. A missing or unreadable file counts as here, the safe side,
/// and an unreadable one sets `problem`.
pub(crate) fn read_away(state_folder: &Path) -> AwayRead {
    let parsed = match fs::read_to_string(state_folder.join(AWAY_FILE)) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(AwayState::default()),
        Err(error) => Err(error.to_string()),
    };
    match parsed {
        Ok(state) => AwayRead {
            state,
            problem: None,
        },
        Err(reason) => AwayRead {
            state: AwayState::default(),
            problem: Some(format!(
                "away: away.json could not be read, so the user counts as here: {reason}"
            )),
        },
    }
}

/// What `start_away` did.
#[derive(Debug)]
pub(crate) enum AwayStart {
    /// The user was here, and `since` is now. `replaced_unreadable`
    /// says the old file could not be read and its periods are lost.
    Started {
        since: SavedTime,
        replaced_unreadable: bool,
    },
    /// The user was away already, since the saved time. Nothing was
    /// written.
    AlreadyAway { since: SavedTime },
}

/// Sets `since` to `now` and `set_by` to the caller's name, unless
/// the user is away already.
///
/// # Errors
///
/// `HubError::File`, with `away.json` unchanged.
pub(crate) fn start_away(
    state_folder: &Path,
    set_by: Option<&str>,
    now: &Zoned,
) -> Result<AwayStart, HubError> {
    // The lock lasts until `_lock` drops at the end of this function.
    let _lock = take_away_lock(state_folder)?;
    let AwayRead { mut state, problem } = read_away(state_folder);
    if let Some(since) = state.since {
        return Ok(AwayStart::AlreadyAway { since });
    }
    let since = SavedTime::from_now(now);
    state.since = Some(since.clone());
    state.set_by = set_by.map(str::to_owned);
    write_away(state_folder, &state)?;
    Ok(AwayStart::Started {
        since,
        replaced_unreadable: problem.is_some(),
    })
}

/// Moves `since` into `periods` with `now` as its end and keeps the
/// newest `MAX_PERIODS`. Returns `None` with no write when the user
/// was here already or the file could not be read.
///
/// # Errors
///
/// `HubError::File`, with `away.json` unchanged.
pub(crate) fn stop_away(state_folder: &Path, now: &Zoned) -> Result<Option<AwayPeriod>, HubError> {
    // The lock lasts until `_lock` drops at the end of this function.
    let _lock = take_away_lock(state_folder)?;
    let mut state = read_away(state_folder).state;
    let Some(from) = state.since.take() else {
        return Ok(None);
    };
    let period = AwayPeriod {
        from,
        to: SavedTime::from_now(now),
    };
    state.periods.insert(0, period.clone());
    state.periods.truncate(MAX_PERIODS);
    write_away(state_folder, &state)?;
    Ok(Some(period))
}

/// Takes `away.json.lock`, making the state folder first on a PC
/// where no hub has written it yet.
fn take_away_lock(state_folder: &Path) -> Result<FileLock, HubError> {
    fs::create_dir_all(state_folder).map_err(|source| HubError::File {
        path: state_folder.to_owned(),
        source,
    })?;
    take_file_lock(&state_folder.join(AWAY_LOCK))
}

/// Replaces `away.json` whole, so a reader needs no lock.
fn write_away(state_folder: &Path, state: &AwayState) -> Result<(), HubError> {
    let path = state_folder.join(AWAY_FILE);
    let text = serde_json::to_string_pretty(state).map_err(|error| HubError::File {
        path: path.clone(),
        source: error.into(),
    })?;
    write_file_whole(&path, &text)
}

/// How `format_away_time` writes the day.
#[derive(Clone, Copy)]
pub(crate) enum TimeForm {
    /// `17:51` on `now`'s day, and `2026-12-13 17:51` on any other.
    Short,
    /// Always with the date, for text that is read later.
    Dated,
}

/// Returns `time` in the time zone of `now`, in the form `form`
/// names. Every away time that `hub` prints goes through here.
pub(crate) fn format_away_time(time: &SavedTime, now: &Zoned, form: TimeForm) -> String {
    let local = time.at.to_zoned(now.time_zone().clone());
    let same_day = local.date() == now.date();
    match form {
        TimeForm::Short if same_day => local.strftime("%H:%M").to_string(),
        TimeForm::Short | TimeForm::Dated => local.strftime("%Y-%m-%d %H:%M").to_string(),
    }
}

/// How long the user is away before `find_shown_problem` expects the
/// away plugin's mark.
const SHOWN_AFTER: SignedDuration = SignedDuration::from_mins(10);

/// The away plugin writes this file, and `hub` only reads it.
const SHOWN_FILE: &str = "away-shown.json";

/// The part of `away-shown.json` that `hub status` reads.
#[derive(Deserialize)]
struct ShownMark {
    since: String,
}

/// Returns the problem line for `hub status` when the user has been
/// away `SHOWN_AFTER` or longer and `away-shown.json` names another
/// start time. A missing file gives `None`, as on a PC without the
/// plugin, but an unreadable one gives the line, because the file
/// shows that the plugin is installed.
pub(crate) fn find_shown_problem(
    state_folder: &Path,
    state: &AwayState,
    now: &Zoned,
) -> Option<String> {
    let since = state.since.as_ref()?;
    if now.timestamp().duration_since(since.at) < SHOWN_AFTER {
        return None;
    }
    let shown = match fs::read_to_string(state_folder.join(SHOWN_FILE)) {
        Ok(text) => serde_json::from_str::<ShownMark>(&text).ok(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => None,
    };
    if shown.is_some_and(|mark| mark.since == since.text) {
        return None;
    }
    Some(format!(
        "away: no OpenCode session got the away line for {}; check the pde-away plugin",
        format_away_time(since, now, TimeForm::Short)
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A state folder of its own under the system's temporary folder,
    /// removed on drop.
    struct TempState {
        path: PathBuf,
    }

    impl TempState {
        /// Makes an empty state folder named after `test`.
        fn new(test: &str) -> TempState {
            let path = std::env::temp_dir().join(format!("hub-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            TempState { path }
        }
    }

    impl Drop for TempState {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// A time on 2026-12-14 at the offset -05:00, such as `17:51`.
    fn make_time(time: &str) -> Zoned {
        format!("2026-12-14T{time}:00-05:00[-05:00]")
            .parse()
            .unwrap()
    }

    /// A broken file reads as here with a problem line, since here is
    /// the safe side. Read as away, it would let picks go ahead while
    /// the user is at the desk.
    #[test]
    fn read_away_reads_broken_file_as_here() {
        let cases = [
            ("not-json", "{"),
            ("no-offset", r#"{"since": "2026-12-14T17:51:00"}"#),
        ];

        for (case_name, text) in cases {
            let state = TempState::new(&format!("read-away-{case_name}"));
            fs::write(state.path.join(AWAY_FILE), text).unwrap();

            let read = read_away(&state.path);

            assert!(read.state.since.is_none(), "{case_name}");
            assert!(read.problem.is_some(), "{case_name}");
        }
    }

    /// The user reads away times in the zone of the hub's clock, never
    /// the saved form, and a time from another day needs its date.
    #[test]
    fn format_away_time_uses_zone_and_day() {
        let since = SavedTime::from_now(&make_time("17:51"));
        let next_day: Zoned = "2026-12-15T09:00:00-05:00[-05:00]".parse().unwrap();
        let in_utc: Zoned = "2026-12-14T23:00:00+00:00[UTC]".parse().unwrap();

        let same_day = format_away_time(&since, &make_time("18:30"), TimeForm::Short);
        let other_day = format_away_time(&since, &next_day, TimeForm::Short);
        let other_zone = format_away_time(&since, &in_utc, TimeForm::Short);

        assert_eq!(same_day, "17:51");
        assert_eq!(other_day, "2026-12-14 17:51");
        assert_eq!(other_zone, "22:51");
        assert_eq!(
            format_away_time(&since, &make_time("18:30"), TimeForm::Dated),
            "2026-12-14 17:51"
        );
    }

    /// This line is how a break of the plugin's interface shows. A PC
    /// without the plugin has no `away-shown.json` and must not print
    /// it, and nor must a hub in the first ten minutes away.
    #[test]
    fn find_shown_problem_reports_missing_away_line() {
        let older = include_str!("../../tests/samples/away-shown-older.json");
        let same = r#"{"since": "2026-12-14T17:51:00-05:00"}"#;
        let line =
            "away: no OpenCode session got the away line for 17:51; check the pde-away plugin";
        let cases = [
            ("older-since", Some(older), "18:02", Some(line)),
            ("unreadable", Some("{"), "18:02", Some(line)),
            ("same-since", Some(same), "18:02", None),
            ("no-file", None, "18:02", None),
            ("nine-minutes", Some(older), "18:00", None),
        ];

        for (case_name, shown, clock, expected) in cases {
            let state = TempState::new(&format!("shown-{case_name}"));
            if let Some(text) = shown {
                fs::write(state.path.join(SHOWN_FILE), text).unwrap();
            }
            let away = AwayState {
                since: Some(SavedTime::from_now(&make_time("17:51"))),
                ..AwayState::default()
            };

            let problem = find_shown_problem(&state.path, &away, &make_time(clock));

            assert_eq!(problem.as_deref(), expected, "{case_name}");
        }
    }
}
