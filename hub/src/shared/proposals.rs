//! Keeps each groomer proposal until the user decides it. A
//! proposal is one suggested change to a draft card, or one
//! suggested new card. Each is one file,
//! `~/.local/state/pde/hub/proposals/<id>.json`, and `declines.jsonl`
//! beside that folder lists what the user turned down.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::HubError;
use super::run_folder::{FileLock, take_file_lock, write_file_whole};
use crate::external::cards::CardKey;

/// Whether a proposal changes a draft card or suggests a new card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalKind {
    Refinement,
    NewCard,
}

/// Only a waiting proposal counts toward the limit. A stale one names
/// a draft that changed or left the draft stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    Waiting,
    Stale,
}

/// One file of the proposal store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    /// The file's name without `.json`, in lowercase hex.
    pub id: String,
    pub kind: ProposalKind,
    pub state: ProposalState,
    /// The draft a refinement changes. `None` for a new card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<CardKey>,
    /// The draft's `CardNote::content_sha256` when the groomer read
    /// it. `None` for a new card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
    pub title: String,
    pub context: String,
    pub acceptance_criteria: Vec<String>,
    /// Commands that show the criteria hold, such as `cargo test`.
    pub checks: Vec<String>,
    /// `file:line` references in the project's repository.
    pub evidence: Vec<String>,
    /// The hash of the project's goal notes the groomer read.
    pub goals_sha256: String,
    pub project: String,
    pub created_at: Timestamp,
}

/// One line of `declines.jsonl`, a proposal the user turned down.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Decline {
    /// `None` for a declined new card, which is matched by its title.
    #[serde(default)]
    pub card: Option<CardKey>,
    pub title: String,
    #[serde(default)]
    pub content_sha256: Option<String>,
    pub goals_sha256: String,
    pub reason: String,
}

/// Held while one run counts and saves proposals, so two runs cannot
/// both save up to the limit.
pub struct ProposalLock {
    _lock: FileLock,
}

/// The proposal files and the declines file of this PC, under
/// `~/.local/state/pde/hub`.
pub struct ProposalStore {
    folder: PathBuf,
}

impl ProposalStore {
    /// Returns the store under the state folder, `~/.local/state/pde`.
    /// It makes no folder until `lock` or `save` runs.
    pub fn new(state_folder: &Path) -> ProposalStore {
        ProposalStore {
            folder: state_folder.join("hub"),
        }
    }

    /// Waits for the store's lock and holds it until the result is
    /// dropped. It makes the store's folder when that is missing.
    pub fn lock(&self) -> Result<ProposalLock, HubError> {
        let proposals = self.folder.join("proposals");
        fs::create_dir_all(&proposals).map_err(|source| HubError::File {
            path: proposals,
            source,
        })?;
        let lock = take_file_lock(&self.folder.join("proposals.lock"))?;
        Ok(ProposalLock { _lock: lock })
    }

    /// Returns every proposal, waiting and stale, in ID order. A store
    /// with no folder yet holds none.
    ///
    /// # Errors
    ///
    /// `HubError::File` for a file it cannot read or parse, and for one
    /// not named for the `id` it holds, since `remove` deletes by ID and
    /// would delete another file.
    pub fn list(&self) -> Result<Vec<Proposal>, HubError> {
        let folder = self.folder.join("proposals");
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(HubError::File {
                    path: folder,
                    source,
                });
            }
        };
        let mut proposals = Vec::new();
        for entry in entries {
            let path = entry
                .map_err(|source| HubError::File {
                    path: folder.clone(),
                    source,
                })?
                .path();
            // `write_file_whole` leaves a `.tmp` file here while it writes.
            let is_proposal = path.extension().is_some_and(|ending| ending == "json");
            if !is_proposal {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|source| HubError::File {
                path: path.clone(),
                source,
            })?;
            let proposal: Proposal =
                serde_json::from_str(&text).map_err(|error| make_data_error(&path, &error))?;
            let is_named_for_id = path
                .file_stem()
                .is_some_and(|stem| stem == proposal.id.as_str());
            if !is_named_for_id {
                let reason = format!("the file holds the id {}", proposal.id);
                return Err(HubError::File {
                    path,
                    source: io::Error::new(io::ErrorKind::InvalidData, reason),
                });
            }
            proposals.push(proposal);
        }
        proposals.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(proposals)
    }

    /// Writes `proposals/<id>.json` whole, replacing a file of the
    /// same ID.
    ///
    /// # Errors
    ///
    /// `HubError::NotDone` for a refinement that lacks its card or its
    /// hash, or a new card that has either, so the kind and the fields
    /// never disagree in a saved file.
    pub fn save(&self, proposal: &Proposal) -> Result<(), HubError> {
        let names_card = proposal.card.is_some() && proposal.content_sha256.is_some();
        let names_no_card = proposal.card.is_none() && proposal.content_sha256.is_none();
        let fields_match_kind = match proposal.kind {
            ProposalKind::Refinement => names_card,
            ProposalKind::NewCard => names_no_card,
        };
        if !fields_match_kind {
            return Err(HubError::NotDone(format!(
                "proposal {}: a refinement names its card and hash, a new card neither",
                proposal.id
            )));
        }
        let folder = self.folder.join("proposals");
        fs::create_dir_all(&folder).map_err(|source| HubError::File {
            path: folder.clone(),
            source,
        })?;
        let mut text =
            serde_json::to_string_pretty(proposal).expect("a proposal always serializes");
        text.push('\n');
        write_file_whole(&folder.join(format!("{}.json", proposal.id)), &text)
    }

    /// Removes the proposal's file. A file already gone is not an error.
    pub fn remove(&self, id: &str) -> Result<(), HubError> {
        let path = self.folder.join("proposals").join(format!("{id}.json"));
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(HubError::File { path, source }),
        }
    }

    /// Returns the lines of `declines.jsonl`, oldest first. A missing
    /// file reads as no declines.
    pub fn read_declines(&self) -> Result<Vec<Decline>, HubError> {
        let path = self.folder.join("declines.jsonl");
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(HubError::File { path, source }),
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).map_err(|error| make_data_error(&path, &error)))
            .collect()
    }
}

/// Returns the error for a store file whose JSON the hub cannot read.
fn make_data_error(path: &Path, error: &serde_json::Error) -> HubError {
    HubError::File {
        path: path.to_owned(),
        source: io::Error::new(io::ErrorKind::InvalidData, error.to_string()),
    }
}
