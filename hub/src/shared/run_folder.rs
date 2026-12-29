//! Names the files in the hub's run folder, and reads and writes
//! reports, notes and the watcher files. Read `RunFolder` first. Every
//! whole-file write goes through `write_file_whole`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use jiff::civil::Date;
use jiff::{Timestamp, Zoned};
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::{AgentName, HubError, Tools};
use crate::commands::rules;
use crate::external::cards::CardKey;

/// The model in `rules.md`, written as `--model '<provider>/<model>#<effort>'`.
static RULES_MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"--model '([^']+)'").unwrap());

/// A regent hub's Pi model in `rules.md`, written as
/// `--regent-model '<provider>/<model>#<thinking level>'`.
static RULES_REGENT_MODEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"--regent-model '([^']+)'").unwrap());

/// The file that keeps the last minute pass's mark.
const MINUTE_MARK_FILE: &str = ".minute-pass.json";
/// The file that names the hub that last ran `hub next` or
/// `hub watch start` in the run.
const RECORDED_HUB_FILE: &str = ".recorded-hub.json";

/// The file `run_auto_approve` writes once the user approves an auto
/// run. No other run folder has one.
pub(crate) const APPROVED_FILE: &str = "approved.md";

/// One unread `report-NAME.md`.
#[derive(Clone, Debug)]
pub(crate) struct ReportFile {
    pub name: String,
    /// Its modification time, which tells one version from the next.
    pub mtime_ns: u64,
    pub age: Duration,
}

/// The names with an unread report, and every name that ever
/// reported, read or not.
#[derive(Debug, Default)]
pub(crate) struct ReportedNames {
    pub unread: BTreeSet<String>,
    pub any: BTreeSet<String>,
}

/// When the last minute pass ran, and what it saw, saved in
/// `.minute-pass.json` so a restarted `run_next` process keeps the
/// limit.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct MinuteMark {
    pub at: Timestamp,
    /// Each agent's Herdr state change count, by name.
    pub state_seqs: BTreeMap<String, u64>,
    /// How many `read` events the log held.
    pub read_count: usize,
    /// The `to-close` and `to-park` sessions the pass found.
    pub finished: Vec<FinishedSession>,
    /// The open cards a merge left in their stage, as the pass found
    /// them. A mark written before this field existed has none.
    #[serde(default)]
    pub merge_waits: Vec<MergeWait>,
}

/// An open card that `card merged` left in its stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct MergeWait {
    pub card: CardKey,
    /// What holds the card, as `card merged` logged it, such as
    /// `3 unticked in Acceptance Criteria`.
    pub why: String,
}

/// A session the minute pass found `to-close` or `to-park`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct FinishedSession {
    pub name: String,
    /// `to-close` or `to-park`.
    pub state: String,
    /// Why, as `run_clean` prints it, such as `DEMO-KB-007 done`.
    pub why: String,
}

/// The hub that last ran `hub next` or `hub watch start` in the run,
/// by its session ID, else by its Herdr pane. Herdr may list that hub
/// with no name, so its name is not kept.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct RecordedHub {
    pub session_id: Option<String>,
    /// The session's program as `ProgramName::to_saved_name` names it,
    /// such as `opencode`. It is text, so a name this version does not
    /// know still loads. Files written before it was saved have none.
    /// It is saved for a later `hub`. This version matches the record
    /// by `session_id` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    pub pane_id: Option<String>,
}

/// Holds a lock file, such as `.watcher.lock` while a `run_next`
/// process runs.
/// Dropping it, or the process ending, lets the next holder in.
pub(crate) struct FileLock {
    _file: File,
}

/// The hub's run folder, checked to exist.
pub struct RunFolder {
    /// Absolute, so a new hub's pane gets a `HUB_RUN` that works from
    /// any folder.
    path: PathBuf,
}

impl RunFolder {
    /// Returns the folder, or `HubError::Usage` when it does not exist.
    pub fn open(path: &Path) -> Result<RunFolder, HubError> {
        match std::path::absolute(path) {
            Ok(absolute) if absolute.is_dir() => Ok(RunFolder { path: absolute }),
            _ => Err(HubError::Usage(format!(
                "no run folder at {}",
                path.display()
            ))),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Lists unread reports with their modification time and age, by
    /// name.
    pub(crate) fn list_reports(&self, now: &Zoned) -> Result<Vec<ReportFile>, HubError> {
        let entries = fs::read_dir(&self.path).map_err(|source| self.make_file_error(source))?;
        let now = SystemTime::from(now.timestamp());
        let mut reports = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| self.make_file_error(source))?;
            let file_name = entry.file_name().to_string_lossy().into_owned();
            let Some(name) = file_name
                .strip_prefix("report-")
                .and_then(|rest| rest.strip_suffix(".md"))
            else {
                continue;
            };
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .map_err(|source| HubError::File {
                    path: entry.path(),
                    source,
                })?;
            let since_epoch = modified
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default();
            reports.push(ReportFile {
                name: name.to_owned(),
                mtime_ns: u64::try_from(since_epoch.as_nanos()).unwrap_or(u64::MAX),
                age: now.duration_since(modified).unwrap_or_default(),
            });
        }
        reports.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(reports)
    }

    /// Returns the names with a `report-NAME.md`, and the names with any
    /// `report-NAME.*` file, archives included.
    pub(crate) fn list_reported_names(&self) -> Result<ReportedNames, HubError> {
        let mut names = ReportedNames::default();
        for file_name in self.list_file_names()? {
            let Some(rest) = file_name.strip_prefix("report-") else {
                continue;
            };
            // Names hold no dot, so the name ends at the first one.
            let Some((name, suffix)) = rest.split_once('.') else {
                continue;
            };
            if suffix == "md" {
                names.unread.insert(name.to_owned());
            }
            names.any.insert(name.to_owned());
        }
        Ok(names)
    }

    /// Returns each NAME from the `- HHMM started NAME (PANE) from HANDOFF`
    /// lines that `run_launch` and `run_start` add to `notes.md`.
    pub(crate) fn list_started_names(&self) -> Result<BTreeSet<String>, HubError> {
        let notes = self.read_optional_file("notes.md")?;
        let names = notes
            .lines()
            .filter_map(|line| {
                let (_, text) = line.strip_prefix("- ")?.split_once(' ')?;
                let (name, _) = text.strip_prefix("started ")?.split_once(" (")?;
                // A note the hub wrote by hand can start with `started` too.
                name.parse::<AgentName>().ok()
            })
            .map(|name| name.as_str().to_owned())
            .collect();
        Ok(names)
    }

    /// Returns the text of NAME's newest report, read or not, by file
    /// time. Returns `None` when NAME never reported.
    pub(crate) fn read_newest_report(&self, name: &str) -> Result<Option<String>, HubError> {
        let Some((_, path)) = self.find_newest_report(name)? else {
            return Ok(None);
        };
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(source) => Err(HubError::File { path, source }),
        }
    }

    /// Returns when NAME last wrote a report, read or not, or `None`
    /// when NAME never reported.
    pub(crate) fn find_newest_report_time(
        &self,
        name: &str,
    ) -> Result<Option<SystemTime>, HubError> {
        Ok(self.find_newest_report(name)?.map(|(modified, _)| modified))
    }

    /// Returns the time and path of NAME's newest report file, read or
    /// not.
    fn find_newest_report(&self, name: &str) -> Result<Option<(SystemTime, PathBuf)>, HubError> {
        let mut newest: Option<(SystemTime, PathBuf)> = None;
        for file_name in self.list_file_names()? {
            let is_names_report = file_name
                .strip_prefix("report-")
                .and_then(|rest| rest.split_once('.'))
                .is_some_and(|(report_name, _)| report_name == name);
            if !is_names_report {
                continue;
            }
            let path = self.path.join(file_name);
            let modified = fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .map_err(|source| HubError::File {
                    path: path.clone(),
                    source,
                })?;
            if newest.as_ref().is_none_or(|(time, _)| modified > *time) {
                newest = Some((modified, path));
            }
        }
        Ok(newest)
    }

    /// Renames a report to its `HHMM` archive name, or `HHMM-2` and
    /// so on within the same minute. Returns `None` when NAME has no
    /// unread report.
    pub(crate) fn archive_report(
        &self,
        name: &AgentName,
        now: &Zoned,
    ) -> Result<Option<PathBuf>, HubError> {
        let name = name.as_str();
        let report = self.path.join(format!("report-{name}.md"));
        let stamp = now.strftime("%H%M").to_string();
        let mut archive = self.path.join(format!("report-{name}.{stamp}.read"));
        let mut count = 2;
        while archive.exists() {
            archive = self
                .path
                .join(format!("report-{name}.{stamp}-{count}.read"));
            count += 1;
        }
        match fs::rename(&report, &archive) {
            Ok(()) => Ok(Some(archive)),
            Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(HubError::File {
                path: report,
                source,
            }),
        }
    }

    /// Writes `report-NAME.md` whole.
    pub(crate) fn write_report(&self, name: &AgentName, text: &str) -> Result<(), HubError> {
        let report = self.path.join(format!("report-{}.md", name.as_str()));
        write_file_whole(&report, text)
    }

    /// Appends `- HHMM TEXT` to `notes.md`, after a `## YYYY-MM-DD`
    /// heading when the last heading is another day. Returns `HHMM`.
    pub(crate) fn append_note_line(&self, text: &str, now: &Zoned) -> Result<String, HubError> {
        let existing = self.read_optional_file("notes.md")?;
        let today = now.strftime("%Y-%m-%d").to_string();
        let stamp = now.strftime("%H%M").to_string();
        let last_heading = existing
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("## "));
        let mut addition = String::new();
        if !existing.is_empty() && !existing.ends_with('\n') {
            addition.push('\n');
        }
        if last_heading.map(str::trim) != Some(today.as_str()) {
            addition.push_str(&format!("## {today}\n"));
        }
        addition.push_str(&format!("- {stamp} {text}\n"));
        let notes = self.path.join("notes.md");
        let appended = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&notes)
            .and_then(|mut file| file.write_all(addition.as_bytes()));
        appended.map_err(|source| HubError::File {
            path: notes,
            source,
        })?;
        Ok(stamp)
    }

    /// Returns the model of the last `--model '...'` in a live rule of
    /// `rules.md`, or an error when no live rule names one. A line the
    /// user never approved counts only through the date in the
    /// `rules-adopt-pending` file.
    ///
    /// # Errors
    ///
    /// `HubError::NotDone` naming the file's full path when no live
    /// rule names the model, and saying to run `hub rules import` when
    /// an unapproved rule does. `HubError::File` when `rules.md`,
    /// `rules-approved.json` or `rules-adopt-pending` cannot be read.
    pub(crate) fn read_rules_model(
        &self,
        tools: &Tools<'_>,
        today: Date,
    ) -> Result<String, HubError> {
        self.find_model_in_live_rules(&RULES_MODEL, tools, today, "--model")
    }

    /// Returns the model of the last `--regent-model '...'` in a live
    /// rule of `rules.md`, with the errors of `read_rules_model`.
    pub(crate) fn read_rules_regent_model(
        &self,
        tools: &Tools<'_>,
        today: Date,
    ) -> Result<String, HubError> {
        self.find_model_in_live_rules(&RULES_REGENT_MODEL, tools, today, "--regent-model")
    }

    /// Returns the model in the last live rule that names one, or an
    /// error naming the file's full path and `flag`. The model is the
    /// text the pattern's first group captures.
    fn find_model_in_live_rules(
        &self,
        pattern: &Regex,
        tools: &Tools<'_>,
        today: Date,
        flag: &str,
    ) -> Result<String, HubError> {
        let sorted = rules::read_sorted_rules(self, tools, today)?;
        if let Some(last) = sorted
            .list_live_rules()
            .flat_map(|line| pattern.captures_iter(line))
            .last()
        {
            return Ok(last[1].to_owned());
        }
        let rules = self.path.join("rules.md");
        if sorted.unapproved.iter().any(|line| pattern.is_match(line)) {
            return Err(HubError::NotDone(format!(
                "{} has a {flag} '...' line the user has not approved; run hub rules import",
                rules.display()
            )));
        }
        Err(HubError::NotDone(format!(
            "{} has no live {flag} '...' rule",
            rules.display()
        )))
    }

    /// Tells whether this folder holds an auto run the user approved.
    /// The run-folder search uses it to tell auto runs from the user's
    /// own hub.
    pub(crate) fn is_approved_auto_run(&self) -> Result<bool, HubError> {
        Ok(self.read_file_if_exists(APPROVED_FILE)?.is_some())
    }

    /// Returns the last minute mark, or `None` before the first pass or
    /// when the file does not parse.
    pub(crate) fn read_minute_mark(&self) -> Result<Option<MinuteMark>, HubError> {
        let text = self.read_file_if_exists(MINUTE_MARK_FILE)?;
        Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
    }

    /// Writes the minute mark whole.
    pub(crate) fn write_minute_mark(&self, mark: &MinuteMark) -> Result<(), HubError> {
        let path = self.path.join(MINUTE_MARK_FILE);
        let text = serde_json::to_string(mark).map_err(|error| HubError::File {
            path: path.clone(),
            source: error.into(),
        })?;
        write_file_whole(&path, &text)
    }

    /// Writes this process's ID to `.watcher-pid`, which tells an
    /// older `run_next` process to stop.
    pub(crate) fn claim_watcher(&self, process_id: u32) -> Result<(), HubError> {
        write_file_whole(&self.path.join(".watcher-pid"), &format!("{process_id}\n"))
    }

    /// Names the hub that runs the command now as the run's hub, so the
    /// sidebar finds it by its work, whatever its name.
    pub(crate) fn record_hub(&self, hub: &RecordedHub) -> Result<(), HubError> {
        let path = self.path.join(RECORDED_HUB_FILE);
        let text = serde_json::to_string(hub).map_err(|error| HubError::File {
            path: path.clone(),
            source: error.into(),
        })?;
        write_file_whole(&path, &text)
    }

    /// Returns the recorded hub and when it was recorded, or `None`
    /// when no hub was recorded or the file does not parse.
    pub(crate) fn read_recorded_hub(&self) -> Result<Option<(RecordedHub, SystemTime)>, HubError> {
        let path = self.path.join(RECORDED_HUB_FILE);
        let Some(text) = self.read_file_if_exists(RECORDED_HUB_FILE)? else {
            return Ok(None);
        };
        let recorded_at = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .map_err(|source| HubError::File { path, source })?;
        Ok(serde_json::from_str(&text)
            .ok()
            .map(|hub| (hub, recorded_at)))
    }

    /// Waits for the lock on `.watcher.lock` and holds it.
    pub(crate) fn take_watcher_lock(&self) -> Result<FileLock, HubError> {
        take_file_lock(&self.path.join(".watcher.lock"))
    }

    /// Tells whether a `run_next` process holds the watcher lock now,
    /// by trying it.
    pub(crate) fn is_watcher_running(&self) -> Result<bool, HubError> {
        is_file_locked(&self.path.join(".watcher.lock"))
    }

    /// Tells whether a newer `run_next` process claimed the watcher.
    pub(crate) fn is_superseded(&self, process_id: u32) -> Result<bool, HubError> {
        let claimed = self.read_optional_file(".watcher-pid")?;
        let claimed = claimed.trim();
        Ok(!claimed.is_empty() && claimed != process_id.to_string())
    }

    /// Returns a file of the run folder, or empty text when it does not
    /// exist.
    pub(crate) fn read_optional_file(&self, file_name: &str) -> Result<String, HubError> {
        Ok(self.read_file_if_exists(file_name)?.unwrap_or_default())
    }

    /// Returns a file of the run folder, or `None` when it does not
    /// exist. Use it when a missing file changes what the caller does,
    /// such as an auto run with no `approved.md`.
    pub(crate) fn read_file_if_exists(&self, file_name: &str) -> Result<Option<String>, HubError> {
        let path = self.path.join(file_name);
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(HubError::File { path, source }),
        }
    }

    /// Returns the name of every file in the folder.
    fn list_file_names(&self) -> Result<Vec<String>, HubError> {
        let entries = fs::read_dir(&self.path).map_err(|source| self.make_file_error(source))?;
        entries
            .map(|entry| {
                entry
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .map_err(|source| self.make_file_error(source))
            })
            .collect()
    }

    /// Returns the failure to read the folder itself.
    fn make_file_error(&self, source: io::Error) -> HubError {
        HubError::File {
            path: self.path.clone(),
            source,
        }
    }
}

/// Splits a `--model` value, such as `claude-code/claude-opus-5-5#high`,
/// into the model and its effort. The effort is `None` when the value
/// has no `#` or nothing after it.
pub(crate) fn split_model_effort(value: &str) -> (&str, Option<&str>) {
    match value.split_once('#') {
        Some((base, effort)) => (base, Some(effort).filter(|effort| !effort.is_empty())),
        None => (value, None),
    }
}

/// Waits for the lock on the file at `path`, making the file when it
/// is missing, and holds it. It never follows a link at `path`, so it
/// makes no lock file outside the folder.
pub(crate) fn take_file_lock(path: &Path) -> Result<FileLock, HubError> {
    let locked = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .and_then(|file| file.lock().map(|()| file));
    match locked {
        Ok(file) => Ok(FileLock { _file: file }),
        Err(source) => Err(HubError::File {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Takes the lock on the file at `path` when no process holds it,
/// making the file when it is missing. Returns `None` when another
/// process holds it, without waiting.
pub(crate) fn try_take_file_lock(path: &Path) -> Result<Option<FileLock>, HubError> {
    let wrap_file_error = |source| HubError::File {
        path: path.to_owned(),
        source,
    };
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
        .map_err(wrap_file_error)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(FileLock { _file: file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(source)) => Err(wrap_file_error(source)),
    }
}

/// Tells whether a process holds the lock on the file at `path` now,
/// by trying it. A missing file is not locked.
pub(crate) fn is_file_locked(path: &Path) -> Result<bool, HubError> {
    let wrap_file_error = |source| HubError::File {
        path: path.to_owned(),
        source,
    };
    let file = match File::open(path) {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => return Err(wrap_file_error(source)),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(source)) => Err(wrap_file_error(source)),
    }
}

/// Replaces a file through a temporary file and a rename, so a reader
/// never sees half of it. It follows no symbolic link at the temporary
/// file's path.
pub(crate) fn write_file_whole(path: &Path, text: &str) -> Result<(), HubError> {
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    // The dot keeps the temporary file out of `list_reports`.
    let temporary = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    // An error of the first two steps names the temporary file, since that
    // is the path something blocks.
    let made = remove_leftover_file(&temporary)
        .and_then(|()| create_new_file(&temporary))
        .map_err(|source| HubError::File {
            path: temporary.clone(),
            source,
        });
    let written = made.and_then(|mut file| {
        file.write_all(text.as_bytes())
            .and_then(|()| fs::rename(&temporary, path))
            .map_err(|source| HubError::File {
                path: path.to_owned(),
                source,
            })
    });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Removes what an earlier write left at `path`, which may be a link. A
/// removal takes the link away and leaves its target alone.
fn remove_leftover_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Makes the file at `path` and fails when anything is there, a link
/// included. So a link put there after `remove_leftover_file` stops the
/// write.
fn create_new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}
