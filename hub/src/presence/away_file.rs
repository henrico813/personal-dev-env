//! Keeps whether the user is away in `away.json`. It is one file per PC
//! that every hub reads. Read `read_away` first. Only `presence/mod.rs`
//! writes the file, through `start_away` and `stop_away`.
//! `board/since_events.rs` is unrelated and builds the board's "since you
//! left" block.

use std::fs;
use std::io;
use std::path::Path;

use jiff::{SignedDuration, Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use crate::shared::HubError;
use crate::shared::run_folder::{FileLock, take_file_lock, write_file_whole};

/// How many ended periods `away.json` keeps. `hub` writes them and
/// reads none.
pub(crate) const MAX_PERIODS: usize = 60;

const AWAY_FILE: &str = "away.json";

/// Each writer holds this lock from its read to its rename, so two
/// hubs never drop each other's change.
const AWAY_LOCK: &str = "away.json.lock";

/// A time as a state file holds it, such as
/// `2026-12-14T17:51:00+00:00`. It keeps the saved text beside the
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

/// Refuses a text with no offset, so `read_away` treats a file that
/// holds one as unreadable.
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
    /// The Herdr name of the session that started the newest away
    /// period.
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
/// file. A missing or unreadable file counts as here, so questions
/// wait for the user instead of going ahead as picks. An unreadable
/// file also sets `problem`.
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

/// Tells whether the user is away. A missing or unreadable `away.json`
/// counts as here.
pub(crate) fn is_user_away(state_folder: &Path) -> bool {
    read_away(state_folder).state.since.is_some()
}

/// What `start_away` did.
#[derive(Debug)]
pub(crate) enum AwayStart {
    /// The user was here. `since` is the start time just saved.
    /// `replaced_unreadable` says the old file could not be read and
    /// its periods are lost.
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
/// `HubError::File` when the lock cannot be taken or the file cannot
/// be written, with `away.json` unchanged.
pub(crate) fn start_away(
    state_folder: &Path,
    set_by: Option<&str>,
    now: &Zoned,
) -> Result<AwayStart, HubError> {
    // Named `_lock`, not `_`, so the lock lasts until the return.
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
/// `HubError::File` when the lock cannot be taken or the file cannot
/// be written, with `away.json` unchanged.
pub(crate) fn stop_away(state_folder: &Path, now: &Zoned) -> Result<Option<AwayPeriod>, HubError> {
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
    /// `17:51` when the time falls on the day the command runs, and
    /// `2026-12-13 17:51` on any other day.
    Short,
    /// Always with the date, for text that is read later.
    Dated,
}

/// Returns `time` in the time zone of `now`, in the form `form`
/// names. Every away time that `hub` prints for a person to read goes
/// through here. `hub board --json` prints the saved text instead.
pub(crate) fn format_away_time(time: &SavedTime, now: &Zoned, form: TimeForm) -> String {
    let local = time.at.to_zoned(now.time_zone().clone());
    let same_day = local.date() == now.date();
    match form {
        TimeForm::Short if same_day => local.strftime("%H:%M").to_string(),
        TimeForm::Short | TimeForm::Dated => local.strftime("%Y-%m-%d %H:%M").to_string(),
    }
}

/// How long the user is away before `hub status` expects
/// `away-shown.json` to name the current start time.
const SHOWN_AFTER: SignedDuration = SignedDuration::from_mins(10);

/// The file where pde-away, an OpenCode plugin outside this crate,
/// saves the start time of the away period it last told the sessions
/// about. The plugin tells each session that the user is away, which
/// is the away line. `hub` only reads the file.
const SHOWN_FILE: &str = "away-shown.json";

/// The part of `away-shown.json` that `hub status` reads.
#[derive(Deserialize)]
struct ShownMark {
    since: String,
}

/// Returns the problem line for `hub status` when the user has been
/// away ten minutes (`SHOWN_AFTER`) or longer and `away-shown.json`
/// names another start time. A missing file gives `None`, as when the
/// plugin is not installed. An unreadable file gives the line, since
/// the file shows that the plugin is installed.
pub(crate) fn find_away_line_problem(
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
