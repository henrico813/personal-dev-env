//! Keeps each groomer proposal until the user decides it. A
//! proposal is one suggested change to a draft card, or one
//! suggested new card. Each is one file,
//! `~/.local/state/pde/hub/proposals/<id>.json`, and `declines.jsonl`
//! beside that folder lists what the user turned down.
//! `follow-ups.jsonl`, also beside it, holds each follow-up note a
//! session's report left, and marks the ones a groom run consumed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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

/// One line of `follow-ups.jsonl`, a note from a report about work
/// outside its card. A groom run gives it to the groomer once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowUp {
    /// The SHA-256 of the project, card, file reference and note in
    /// lowercase hex, so the same note sent twice is one line.
    pub id: String,
    /// The card of the session that reported. `None`, saved as
    /// `null`, for a session with no card.
    #[serde(default)]
    pub source_card: Option<CardKey>,
    pub project: String,
    /// The report's `file`, such as `src/upload.rs`.
    pub file_ref: String,
    pub note: String,
    /// When the report that first held the note was sent.
    pub at: Timestamp,
    /// True once a groom run gave the note to the groomer and finished.
    pub consumed: bool,
}

impl FollowUp {
    /// Returns a note no groom run has consumed. Its `id` is made
    /// from every argument but `at`, so a report sent again gives the
    /// same `id`.
    pub fn new(
        project: &str,
        source_card: Option<CardKey>,
        file_ref: &str,
        note: &str,
        at: Timestamp,
    ) -> FollowUp {
        let card = source_card.as_ref().map_or("", CardKey::as_str);
        let mut hasher = Sha256::new();
        // A NUL byte ends each part, so `a` and `bc` never hash as
        // `ab` and `c` do.
        for part in [project, card, file_ref, note] {
            hasher.update(part.as_bytes());
            hasher.update([0]);
        }
        let digest = hasher.finalize();
        FollowUp {
            id: digest.iter().map(|byte| format!("{byte:02x}")).collect(),
            source_card,
            project: project.to_owned(),
            file_ref: file_ref.to_owned(),
            note: note.to_owned(),
            at,
            consumed: false,
        }
    }
}

/// Held while a groom run saves one project's proposals or removes
/// stale ones, and never while its groomer works.
pub struct ProposalLock {
    _lock: FileLock,
}

/// Held for a whole `hub groom` run. Only groom runs add proposals, so
/// with one run at a time the waiting count a run starts with never
/// grows under it.
pub struct GroomRunLock {
    _lock: FileLock,
}

/// One line of `follow-ups.jsonl`. A line that does not parse is kept
/// as its text, so a rewrite leaves it for a person to fix.
enum FollowUpLine {
    Note(FollowUp),
    Unreadable(String),
}

/// The proposal files, the declines file and the follow-up notes
/// file of this PC, under `~/.local/state/pde/hub`.
pub struct ProposalStore {
    folder: PathBuf,
}

impl ProposalStore {
    /// Returns the store under the state folder, `~/.local/state/pde`.
    /// It makes no folder until a method that writes runs.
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

    /// Adds each note whose `id` no line of `follow-ups.jsonl` holds,
    /// consumed or not. So a report sent twice adds no line, and never
    /// brings back a note a groom run already consumed. It waits only
    /// for that file's own lock, never for `lock`.
    pub fn save_follow_ups(&self, notes: &[FollowUp]) -> Result<(), HubError> {
        if notes.is_empty() {
            return Ok(());
        }
        let _lock = self.lock_follow_ups()?;
        let mut lines = self.read_follow_ups()?;
        for note in notes {
            let is_new = lines.iter().all(|line| match line {
                FollowUpLine::Note(saved) => saved.id != note.id,
                FollowUpLine::Unreadable(_) => true,
            });
            if is_new {
                lines.push(FollowUpLine::Note(note.clone()));
            }
        }
        self.write_follow_ups(&lines)
    }

    /// Returns the project's notes that no groom run has consumed, oldest
    /// first. A missing file reads as no notes, and a line that is not a
    /// note is skipped. It takes no lock and writes no file.
    pub fn list_unconsumed_follow_ups(&self, project: &str) -> Result<Vec<FollowUp>, HubError> {
        let lines = self.read_follow_ups()?;
        let unconsumed = lines.into_iter().filter_map(|line| match line {
            FollowUpLine::Note(note) if note.project == project && !note.consumed => Some(note),
            _ => None,
        });
        Ok(unconsumed.collect())
    }

    /// Marks the notes with these IDs as consumed and removes no line.
    /// A note saved after the IDs were listed stays unconsumed.
    pub fn mark_follow_ups_consumed(&self, ids: &[String]) -> Result<(), HubError> {
        if ids.is_empty() {
            return Ok(());
        }
        let _lock = self.lock_follow_ups()?;
        let mut lines = self.read_follow_ups()?;
        for line in &mut lines {
            if let FollowUpLine::Note(note) = line
                && ids.contains(&note.id)
            {
                note.consumed = true;
            }
        }
        self.write_follow_ups(&lines)
    }

    /// Takes the lock that keeps two `hub groom` runs apart, and holds
    /// it until the result is dropped. When another run holds it, it
    /// calls `on_wait`, then waits for that run to end. It makes the
    /// store's folder when that is missing.
    pub fn lock_groom_runs(&self, on_wait: impl FnOnce()) -> Result<GroomRunLock, HubError> {
        fs::create_dir_all(&self.folder).map_err(|source| HubError::File {
            path: self.folder.clone(),
            source,
        })?;
        let path = self.folder.join("groom.lock");
        let lock = super::run_folder::take_file_lock_or_announce_wait(&path, on_wait)?;
        Ok(GroomRunLock { _lock: lock })
    }

    /// Waits for the lock of `follow-ups.jsonl`, and makes the store's
    /// folder when that is missing. A caller holds it for one read and
    /// rewrite, so no caller waits long.
    fn lock_follow_ups(&self) -> Result<FileLock, HubError> {
        fs::create_dir_all(&self.folder).map_err(|source| HubError::File {
            path: self.folder.clone(),
            source,
        })?;
        take_file_lock(&self.folder.join("follow-ups.lock"))
    }

    /// Returns every line of `follow-ups.jsonl`, oldest first. A
    /// missing file reads as no lines. One bad line, such as a write a
    /// crash cut short, must not stop every report and groom run.
    fn read_follow_ups(&self) -> Result<Vec<FollowUpLine>, HubError> {
        let path = self.folder.join("follow-ups.jsonl");
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(HubError::File { path, source }),
        };
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        let parse_line = |line: &str| match serde_json::from_str(line) {
            Ok(note) => FollowUpLine::Note(note),
            Err(_) => FollowUpLine::Unreadable(line.to_owned()),
        };
        Ok(lines.map(parse_line).collect())
    }

    /// Replaces `follow-ups.jsonl` with these lines, one JSON object
    /// each, and each unreadable line as it was. A reader sees the old
    /// file or the new one, never half.
    fn write_follow_ups(&self, lines: &[FollowUpLine]) -> Result<(), HubError> {
        let mut text = String::new();
        for line in lines {
            match line {
                FollowUpLine::Note(note) => {
                    let json =
                        serde_json::to_string(note).expect("a follow-up note always serializes");
                    text.push_str(&json);
                }
                FollowUpLine::Unreadable(raw) => text.push_str(raw),
            }
            text.push('\n');
        }
        write_file_whole(&self.folder.join("follow-ups.jsonl"), &text)
    }
}

/// Returns the error for a store file whose JSON the hub cannot read.
fn make_data_error(path: &Path, error: &serde_json::Error) -> HubError {
    HubError::File {
        path: path.to_owned(),
        source: io::Error::new(io::ErrorKind::InvalidData, error.to_string()),
    }
}
