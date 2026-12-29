//! Keeps the session waits of this PC in `hub/session-waits.json`, in
//! the state folder, with a log beside it. A session wait is a flag
//! with its reason, or a question that no card holds. Read
//! `save_session_wait` and `close_session_wait` first.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::shared::HubError;
use crate::shared::run_folder::{take_file_lock, write_file_whole};

/// The folder in the state folder that holds the three files below.
const FOLDER: &str = "hub";
const FILE_NAME: &str = "session-waits.json";
const LOCK_NAME: &str = "session-waits.json.lock";
/// The wait log, which only grows.
const LOG_NAME: &str = "session-waits-log.jsonl";

/// Whether a record is a flag or a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SessionWaitKind {
    Flag,
    Question,
}

/// One record of `session-waits.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SessionWait {
    /// `flag:<session>` or `sq:<n>`. `save_session_wait` sets it, so a
    /// caller leaves it empty.
    pub id: String,
    pub kind: SessionWaitKind,
    pub session: String,
    /// The session's pane when the wait was saved.
    pub pane_id: String,
    /// One line, the reason of a flag or the title of a question.
    pub text: String,
    /// The whole question file's text, for a question only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    pub asked_at: Timestamp,
    /// The session that ran the command, or `unknown` when Herdr cannot
    /// name it.
    pub by: String,
    /// That session's run folder, or `None` when it has none.
    pub run: Option<PathBuf>,
    /// Saved false. Nothing reads it yet, and `hub waiting` works out
    /// at each read whether the session is gone.
    pub gone: bool,
}

impl SessionWait {
    /// Returns the lines of a question under its title, blank lines
    /// left out, as a card keeps a question's lines. A flag has none.
    pub(crate) fn list_question_lines(&self) -> Vec<String> {
        let text = self.question.as_deref().unwrap_or_default();
        text.lines()
            .map(str::trim_end)
            .filter(|line| !line.trim().is_empty())
            .skip(1)
            .map(str::to_owned)
            .collect()
    }
}

/// What `session-waits.json` holds.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SessionWaitFile {
    /// Whether each "needs you" mark set before waits were saved has
    /// been turned into a wait. Saved false, and nothing sets or reads
    /// it yet.
    pub migrated: bool,
    /// The number the next question record takes.
    pub next_id: u32,
    pub waits: Vec<SessionWait>,
}

impl Default for SessionWaitFile {
    fn default() -> SessionWaitFile {
        SessionWaitFile {
            migrated: false,
            next_id: 1,
            waits: Vec::new(),
        }
    }
}

/// Why a wait ends, with the reason or the answer the log keeps.
pub(crate) enum WaitEnd {
    Unflagged(String),
    Answered(String),
    Dropped(String),
}

/// One line of the wait log.
#[derive(Serialize)]
struct LogLine<'a> {
    time: Timestamp,
    /// `saved`, `replaced`, `unflagged`, `answered` or `dropped`.
    event: &'static str,
    id: &'a str,
    session: &'a str,
    text: &'a str,
    by: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    answer: Option<String>,
    /// The text a second flag replaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    old_text: Option<String>,
}

/// Saves `wait` under the file's lock, so two commands at once lose
/// no record, and returns the ID it got, such as `flag:docs-fix` or
/// `sq:7`. A second flag for one session replaces the first, and the
/// log keeps the old text.
///
/// # Errors
///
/// `HubError::NotDone`, changing nothing, when the text is blank, or
/// the session already has a question with this title. `HubError::File`
/// when a file cannot be read, parsed or written.
pub(crate) fn save_session_wait(state: &Path, mut wait: SessionWait) -> Result<String, HubError> {
    if wait.text.trim().is_empty() {
        return Err(HubError::NotDone("a session wait needs text".to_owned()));
    }
    let folder = make_waits_folder(state)?;
    // The lock lasts until `_lock` drops at the end of this function.
    let _lock = take_file_lock(&folder.join(LOCK_NAME))?;
    let mut file = read_session_waits(state)?;
    let mut old_text = None;
    match wait.kind {
        SessionWaitKind::Flag => {
            wait.id = format!("flag:{}", wait.session);
            if let Some(place) = file.waits.iter().position(|saved| saved.id == wait.id) {
                old_text = Some(file.waits.remove(place).text);
            }
        }
        SessionWaitKind::Question => {
            // A rerun after a timeout or a handoff would otherwise add
            // a copy that stays listed after the user answers the first.
            if let Some(copy) = file
                .waits
                .iter()
                .find(|saved| asks_same_question(saved, &wait))
            {
                return Err(HubError::NotDone(format!(
                    "{} already asks '{}' as {}",
                    copy.session, copy.text, copy.id
                )));
            }
            wait.id = format!("sq:{}", file.next_id);
            file.next_id += 1;
        }
    }
    append_log_line(
        &folder,
        &LogLine {
            time: wait.asked_at,
            event: if old_text.is_some() {
                "replaced"
            } else {
                "saved"
            },
            id: &wait.id,
            session: &wait.session,
            text: &wait.text,
            by: &wait.by,
            reason: None,
            answer: None,
            old_text,
        },
    )?;
    let id = wait.id.clone();
    file.waits.push(wait);
    write_session_waits(&folder, &file)?;
    Ok(id)
}

/// Ends the wait with `id` and returns its record, or `None`, changing
/// nothing, when no record has the ID. The log line, with the reason or
/// the answer, `by` and `time`, is written before the record goes, so a
/// failure never loses an answer.
///
/// # Errors
///
/// `HubError::File` when a file cannot be read, parsed or written.
pub(crate) fn close_session_wait(
    state: &Path,
    id: &str,
    ended: WaitEnd,
    by: &str,
    time: Timestamp,
) -> Result<Option<SessionWait>, HubError> {
    let folder = make_waits_folder(state)?;
    // The lock lasts until `_lock` drops at the end of this function.
    let _lock = take_file_lock(&folder.join(LOCK_NAME))?;
    let mut file = read_session_waits(state)?;
    let Some(place) = file.waits.iter().position(|saved| saved.id == id) else {
        return Ok(None);
    };
    let wait = file.waits.remove(place);
    let (event, reason, answer) = match ended {
        WaitEnd::Unflagged(reason) => ("unflagged", Some(reason), None),
        WaitEnd::Answered(answer) => ("answered", None, Some(answer)),
        WaitEnd::Dropped(reason) => ("dropped", Some(reason), None),
    };
    append_log_line(
        &folder,
        &LogLine {
            time,
            event,
            id: &wait.id,
            session: &wait.session,
            text: &wait.text,
            by,
            reason,
            answer,
            old_text: None,
        },
    )?;
    write_session_waits(&folder, &file)?;
    Ok(Some(wait))
}

/// Reads `session-waits.json`, where a missing file is an empty one.
/// A reader needs no lock, since a write replaces the file by a rename.
///
/// # Errors
///
/// `HubError::File` when the file cannot be read or parsed. A writer
/// stops on it, so a damaged file is never written over.
pub(crate) fn read_session_waits(state: &Path) -> Result<SessionWaitFile, HubError> {
    let path = state.join(FOLDER).join(FILE_NAME);
    let wrap_io_error = |source| HubError::File {
        path: path.clone(),
        source,
    };
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| wrap_io_error(error.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(SessionWaitFile::default()),
        Err(error) => Err(wrap_io_error(error)),
    }
}

/// Tells whether a saved wait is a question with the session and the
/// title of a new one.
fn asks_same_question(saved: &SessionWait, wait: &SessionWait) -> bool {
    let is_question = saved.kind == SessionWaitKind::Question;
    let has_same_session = saved.session == wait.session;
    let has_same_title = saved.text == wait.text;
    is_question && has_same_session && has_same_title
}

/// Makes the folder that holds the file, its lock and its log, and
/// returns its path.
fn make_waits_folder(state: &Path) -> Result<PathBuf, HubError> {
    let folder = state.join(FOLDER);
    match fs::create_dir_all(&folder) {
        Ok(()) => Ok(folder),
        Err(source) => Err(HubError::File {
            path: folder,
            source,
        }),
    }
}

/// Adds `line` to the wait log in `folder` as one line of JSON.
fn append_log_line(folder: &Path, line: &LogLine<'_>) -> Result<(), HubError> {
    let path = folder.join(LOG_NAME);
    let wrap_io_error = |source| HubError::File {
        path: path.clone(),
        source,
    };
    let mut text = serde_json::to_string(line).map_err(|error| wrap_io_error(error.into()))?;
    text.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut log| log.write_all(text.as_bytes()))
        .map_err(wrap_io_error)
}

/// Replaces `session-waits.json` in `folder` with `file`, whole.
fn write_session_waits(folder: &Path, file: &SessionWaitFile) -> Result<(), HubError> {
    let path = folder.join(FILE_NAME);
    let text = serde_json::to_string_pretty(file).map_err(|error| HubError::File {
        path: path.clone(),
        source: error.into(),
    })?;
    write_file_whole(&path, &text)
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    /// An empty state folder named for one test. The test removes it
    /// at its end.
    fn make_state_folder(test: &str) -> PathBuf {
        let state = std::env::temp_dir().join(format!("hub-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).unwrap();
        state
    }

    /// A question of `session` titled `text`, saved by `kanban-hub-7`.
    fn make_question(session: &str, text: &str) -> SessionWait {
        SessionWait {
            id: String::new(),
            kind: SessionWaitKind::Question,
            session: session.to_owned(),
            pane_id: format!("w1:{session}"),
            text: text.to_owned(),
            question: Some(format!("## {text}\n")),
            asked_at: "2026-12-24T10:02:00Z".parse().unwrap(),
            by: "kanban-hub-7".to_owned(),
            run: None,
            gone: false,
        }
    }

    /// A wait with no text tells the user nothing to act on, which is
    /// what a bare "needs you" mark did. It must leave no record.
    #[test]
    fn save_session_wait_refuses_empty_text() {
        let state = make_state_folder("waits-empty-text");

        let result = save_session_wait(&state, make_question("docs-fix", "  "));

        assert!(matches!(result, Err(HubError::NotDone(_))));
        assert!(read_session_waits(&state).unwrap().waits.is_empty());
        fs::remove_dir_all(&state).unwrap();
    }

    /// A file the hub cannot parse may still hold every wait on this
    /// PC. A save that started over from an empty list would write
    /// over them, so it must stop and leave the bytes as they are.
    #[test]
    fn save_session_wait_keeps_a_malformed_file() {
        let state = make_state_folder("waits-malformed");
        let path = state.join(FOLDER).join(FILE_NAME);
        fs::create_dir_all(state.join(FOLDER)).unwrap();
        fs::write(&path, "{\"waits\": [{\"id\": \"sq:3\"").unwrap();

        let result = save_session_wait(&state, make_question("docs-fix", "Deploy tonight?"));

        assert!(matches!(result, Err(HubError::File { .. })));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\"waits\": [{\"id\": \"sq:3\""
        );
        fs::remove_dir_all(&state).unwrap();
    }

    /// Every session on this PC saves into the one file, so two saves
    /// often run at once. A save that read the file before it held the
    /// lock would write its list over the other's record.
    #[test]
    fn save_session_wait_keeps_both_writers_records() {
        let state = make_state_folder("waits-two-writers");
        let writers = ["docs-fix", "build-fix", "pr-review", "site-fix"];

        // Each writer saves 25 questions while the others save theirs.
        thread::scope(|scope| {
            for session in writers {
                let state = &state;
                scope.spawn(move || {
                    for number in 0..25 {
                        let title = format!("Question {number}?");
                        save_session_wait(state, make_question(session, &title)).unwrap();
                    }
                });
            }
        });

        let file = read_session_waits(&state).unwrap();
        let mut ids: Vec<&str> = file.waits.iter().map(|wait| wait.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(file.waits.len(), 100);
        assert_eq!(ids.len(), 100);
        assert_eq!(file.next_id, 101);
        fs::remove_dir_all(&state).unwrap();
    }
}
