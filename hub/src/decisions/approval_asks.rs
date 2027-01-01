//! Keeps each approval ask until hub reads its last answer.
//!
//! An ask is one question to the user about one change, which pdev's
//! `request` puts to the user. `hub rules` and `hub goals` ask this way.
//! Read `find_or_store_ask` first, then `send_ask_to_program` and
//! `forget_ask_after_last_answer`. Until its last answer is read, a rerun of the same
//! command by the same agent hands the same bytes to `request` again, which
//! finds the saved request by them and reads its answer.

use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};

use jiff::{Timestamp, Zoned};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::adapters::{ProgramResult, run_request_program};
use crate::external::requests::REQUEST_EXPIRY;
use crate::sessions::facts;
use crate::shared::run_folder::{take_file_lock, write_file_whole};
use crate::shared::{HubError, Outcome, Tools};

/// Asks again after a run that failed and changed nothing.
const RETRY_OPTION: &str = "--retry";

/// Where the commands of one tool, such as `hub rules`, keep their
/// waiting asks.
pub(crate) struct AskFiles<'a> {
    pub(crate) folder: &'a Path,
    /// The file that holds the waiting asks, which only hub writes.
    pub(crate) waiting: &'a str,
    /// The lock held while the waiting file is read and written.
    pub(crate) lock: &'a str,
    /// How a refusal names `folder`, such as `the run folder`.
    pub(crate) folder_name: &'a str,
    /// The command a damaged waiting file sends the agent to first, such
    /// as `hub rules`.
    pub(crate) list_command: &'a str,
}

impl AskFiles<'_> {
    fn join_waiting_path(&self) -> PathBuf {
        self.folder.join(self.waiting)
    }
}

/// The contents of a waiting file.
#[derive(Deserialize)]
struct WaitingFile {
    asks: Vec<WaitingAsk>,
}

/// One ask whose last answer has not been read. A rerun of the same
/// `command_words`, such as `remove Demo 2`, by the same `asker` hands
/// `filed_text` over again and reads this ask's answer. `asker` is the
/// agent name Herdr gives the session that asked, or `None` when hub
/// could not find it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct WaitingAsk {
    asker: Option<String>,
    command_words: String,
    asked_at: Timestamp,
    pub(crate) filed_text: String,
}

/// The ask one run hands to the approval program.
pub(crate) enum StoredAsk<T> {
    /// An ask of the same words and agent that waits for its answer.
    Earlier(WaitingAsk),
    /// A new ask, with what `make_new` returned beside its filed text.
    New(WaitingAsk, T),
}

impl<T> StoredAsk<T> {
    pub(crate) fn as_waiting_ask(&self) -> &WaitingAsk {
        match self {
            StoredAsk::Earlier(entry) | StoredAsk::New(entry, _) => entry,
        }
    }
}

/// Returns the waiting ask of the same command words and agent, or stores
/// a new one that `make_new` builds and checks. `make_new` returns the text
/// to file and any value the caller keeps. The new ask is stored before the
/// user is asked, so a rerun finds it even after this run is killed.
///
/// # Errors
/// Returns what `make_new` returns, and `HubError::Usage` for a waiting file
/// that is not what hub writes there, or for `retry` with no waiting ask.
pub(crate) fn find_or_store_ask<T>(
    tools: &Tools<'_>,
    files: &AskFiles<'_>,
    command_words: String,
    retry: bool,
    now: &Zoned,
    make_new: impl FnOnce() -> Result<(String, T), HubError>,
) -> Result<StoredAsk<T>, HubError> {
    let asker = find_asker_name(tools);
    let _lock = take_file_lock(&files.folder.join(files.lock))?;
    let read = read_waiting_asks(files)?;
    let mut asks = read.clone();
    // pdev drops a request that got no answer this long after the ask.
    asks.retain(|ask| now.timestamp().duration_since(ask.asked_at) <= REQUEST_EXPIRY);
    let earlier = asks
        .iter()
        .find(|ask| ask.asker == asker && ask.command_words == command_words)
        .cloned();
    let stored = match earlier {
        Some(entry) => StoredAsk::Earlier(entry),
        None if retry => {
            return Err(HubError::Usage(format!(
                "--retry found no earlier question of this command to ask again; it works \
                 only after exit 5. Run {} to read the numbers, then run the command \
                 without --retry.",
                files.list_command
            )));
        }
        None => {
            let (filed_text, kept) = make_new()?;
            let entry = WaitingAsk {
                asker,
                command_words,
                asked_at: now.timestamp(),
                filed_text,
            };
            asks.push(entry.clone());
            StoredAsk::New(entry, kept)
        }
    };
    if asks != read {
        write_waiting_asks(files, &asks)?;
    }
    Ok(stored)
}

/// Returns a new token for one ask, 16 random hex digits. The token makes
/// the filed text of each ask its own, so `request` never reads the answer
/// of an older ask of the same change.
pub(crate) fn make_ask_token() -> String {
    format!("{:016x}", RandomState::new().hash_one(0_u8))
}

/// Runs `request [--retry] TOOL ACTION /dev/stdin` in `folder` with `filed`
/// on its standard input, so no request file is left behind, even when
/// this command is killed. `request` takes `--retry` only before the
/// tool's name.
///
/// # Errors
/// Returns `HubError::Exited` with code 1 when the program cannot start.
pub(crate) fn send_ask_to_program(
    program: &Path,
    retry: bool,
    folder: &Path,
    tool_and_action: [&str; 2],
    filed: &str,
) -> Result<ProgramResult, HubError> {
    let retry_option = retry.then_some(RETRY_OPTION);
    let args: Vec<&str> = retry_option.into_iter().chain(tool_and_action).collect();
    run_request_program(program, &args, folder, filed)
}

/// Returns `answer`, and first forgets the ask when `is_last_answer`, so
/// the same words then make a new ask. A failed write of the waiting file
/// only makes a rerun read the same answer again, so `answer` wins over it.
pub(crate) fn forget_ask_after_last_answer(
    files: &AskFiles<'_>,
    entry: &WaitingAsk,
    answer: Result<Outcome, HubError>,
    is_last_answer: bool,
) -> Result<Outcome, HubError> {
    let forgotten = if is_last_answer {
        forget_waiting_ask(files, entry)
    } else {
        Ok(())
    };
    let outcome = answer?;
    forgotten.map(|()| outcome)
}

/// Forgets an ask whose last answer was read, found by its filed text,
/// which the token makes its own. It works under the lock, so two
/// commands never drop each other's ask.
fn forget_waiting_ask(files: &AskFiles<'_>, entry: &WaitingAsk) -> Result<(), HubError> {
    let _lock = take_file_lock(&files.folder.join(files.lock))?;
    let mut asks = read_waiting_asks(files)?;
    asks.retain(|ask| ask.filed_text != entry.filed_text);
    write_waiting_asks(files, &asks)
}

/// Returns the refusal for a waiting file that hub cannot read, or for an
/// ask in it whose filed text does not parse.
pub(crate) fn make_damaged_file_error(files: &AskFiles<'_>) -> HubError {
    HubError::Usage(format!(
        "{} in {} is damaged, so hub cannot tell what an earlier command asked \
         about. Nothing was asked. Delete that file, run {} to read the numbers, \
         then run this command again.",
        files.waiting, files.folder_name, files.list_command
    ))
}

/// Returns the agent name Herdr gives the session that runs this command, as
/// `hub report` finds it, or `None` outside Herdr and when Herdr fails.
fn find_asker_name(tools: &Tools<'_>) -> Option<String> {
    let agent = facts::find_own_agent(tools, tools.own_session).ok()?;
    Some(agent.name).filter(|name| !name.is_empty())
}

/// Reads the asks of the waiting file. A missing file reads as no ask.
///
/// # Errors
/// Returns `HubError::Usage` for a file that is not what hub writes there,
/// since hub then cannot tell what an earlier command asked about.
fn read_waiting_asks(files: &AskFiles<'_>) -> Result<Vec<WaitingAsk>, HubError> {
    let path = files.join_waiting_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(HubError::File { path, source }),
    };
    // Serde also reads a list as a struct's fields in order, so a text that
    // is no JSON object is refused first.
    let raw = serde_json::from_str::<Value>(&text).ok();
    let file = raw
        .filter(Value::is_object)
        .and_then(|raw| serde_json::from_value::<WaitingFile>(raw).ok());
    file.map(|file| file.asks)
        .ok_or_else(|| make_damaged_file_error(files))
}

/// Replaces the waiting file whole. The caller holds the lock.
fn write_waiting_asks(files: &AskFiles<'_>, asks: &[WaitingAsk]) -> Result<(), HubError> {
    let file = json!({"asks": asks});
    let mut text = serde_json::to_string_pretty(&file).expect("text and times always serialize");
    text.push('\n');
    write_file_whole(&files.join_waiting_path(), &text)
}
