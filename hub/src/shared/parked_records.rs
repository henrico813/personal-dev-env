//! Keeps the parked records. Each is one JSON file per parked
//! session, in a folder every hub on the machine shares.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::HubError;
use super::run_folder;
use crate::external::cards::CardKey;

/// What reopening a parked session needs. `run_status` shows its name,
/// card and time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ParkedRecord {
    pub name: String,
    pub session_id: String,
    pub card: CardKey,
    /// The label of the workspace it left, for a new workspace when that
    /// one is gone.
    pub workspace_label: String,
    pub parked_at: Timestamp,
}

/// Holds `.tidy.lock` in the parked folder while one tidy pass, one
/// `run_park` or one reopen runs. Dropping it, or the process ending,
/// lets the next one in.
pub(crate) struct TidyLock {
    _file: File,
}

/// The folder of parked records, `~/.local/state/pde/hub/parked/`,
/// shared by every hub on the machine.
pub struct ParkedFolder {
    folder: PathBuf,
}

impl ParkedFolder {
    pub fn new(folder: PathBuf) -> ParkedFolder {
        ParkedFolder { folder }
    }

    /// Returns every record, sorted by name, skipping files that do not
    /// parse. A missing folder is no records.
    pub(crate) fn list_parked_records(&self) -> Result<Vec<ParkedRecord>, HubError> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(self.make_file_error(source)),
        };
        let mut records = Vec::new();
        for entry in entries {
            let path = entry.map_err(|source| self.make_file_error(source))?.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let record = fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<ParkedRecord>(&bytes).ok());
            records.extend(record);
        }
        records.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(records)
    }

    /// Returns NAME's record, or `None` when it has none or its file
    /// does not parse.
    pub(crate) fn find_parked_record(&self, name: &str) -> Result<Option<ParkedRecord>, HubError> {
        let path = self.make_record_path(name);
        match fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
            Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(HubError::File { path, source }),
        }
    }

    /// Writes a record whole, making the folder first.
    pub(crate) fn save_parked_record(&self, record: &ParkedRecord) -> Result<(), HubError> {
        fs::create_dir_all(&self.folder).map_err(|source| self.make_file_error(source))?;
        let path = self.make_record_path(&record.name);
        let text = serde_json::to_string_pretty(record).map_err(|error| HubError::File {
            path: path.clone(),
            source: error.into(),
        })?;
        run_folder::write_file_whole(&path, &text)
    }

    /// Removes NAME's record. A missing record is not an error.
    pub(crate) fn delete_parked_record(&self, name: &str) -> Result<(), HubError> {
        let path = self.make_record_path(name);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(HubError::File { path, source }),
        }
    }

    /// Waits for the lock on `.tidy.lock` and holds it, so two hubs, or
    /// `run_clean` beside `run_next`, never save or delete records at
    /// once.
    pub(crate) fn take_tidy_lock(&self) -> Result<TidyLock, HubError> {
        fs::create_dir_all(&self.folder).map_err(|source| self.make_file_error(source))?;
        let path = self.folder.join(".tidy.lock");
        let locked = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .and_then(|file| file.lock().map(|()| file));
        match locked {
            Ok(file) => Ok(TidyLock { _file: file }),
            Err(source) => Err(HubError::File { path, source }),
        }
    }

    /// Returns `NAME.json` in the folder. A checked agent name holds no
    /// slash or dot.
    fn make_record_path(&self, name: &str) -> PathBuf {
        self.folder.join(format!("{name}.json"))
    }

    /// Returns the failure to read or make the folder itself.
    fn make_file_error(&self, source: io::Error) -> HubError {
        HubError::File {
            path: self.folder.clone(),
            source,
        }
    }
}
