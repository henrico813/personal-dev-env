//! Keeps each groomer proposal until the user decides it. A
//! proposal is one suggested change to a draft card, or one
//! suggested new card. Each is one file,
//! `~/.local/state/pde/hub/proposals/<id>.json`, and `declines.jsonl`
//! beside that folder lists what the user turned down.
//! `follow-ups.jsonl`, also beside it, holds each follow-up note a
//! session's report left, and marks the ones a groom run consumed.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::HubError;
use super::run_folder::{FileLock, take_file_lock, try_take_file_lock, write_file_whole};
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
    /// The card an accept made for a new card. It is saved before the
    /// file is removed, so once it is saved a second accept makes no
    /// second card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_card: Option<CardKey>,
}

/// One line of `declines.jsonl`, a proposal the user turned down.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// Held while one run counts and saves proposals, so two runs cannot
/// both save up to the limit.
pub struct ProposalLock {
    _lock: FileLock,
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

    /// Takes the store's lock as `lock` does, but returns `None` at once
    /// when another process holds it, as `hub groom` does through its
    /// model call.
    pub fn try_lock(&self) -> Result<Option<ProposalLock>, HubError> {
        let proposals = self.folder.join("proposals");
        fs::create_dir_all(&proposals).map_err(|source| HubError::File {
            path: proposals,
            source,
        })?;
        let lock = try_take_file_lock(&self.folder.join("proposals.lock"))?;
        Ok(lock.map(|lock| ProposalLock { _lock: lock }))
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
            proposals.push(parse_proposal_file(&path, &text)?);
        }
        proposals.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(proposals)
    }

    /// Returns the proposal with this ID, or `None` when no file has
    /// it. An ID that is not lowercase hex names no file, so an ID
    /// such as `../x` reads nothing outside the store.
    ///
    /// # Errors
    ///
    /// `HubError::File` for a file that holds another `id`, as `list`
    /// refuses it.
    pub fn find(&self, id: &str) -> Result<Option<Proposal>, HubError> {
        let is_hex = |letter: char| matches!(letter, '0'..='9' | 'a'..='f');
        let is_store_id = !id.is_empty() && id.chars().all(is_hex);
        if !is_store_id {
            return Ok(None);
        }
        let path = self.folder.join("proposals").join(format!("{id}.json"));
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(HubError::File { path, source }),
        };
        parse_proposal_file(&path, &text).map(Some)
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

    /// Adds one line to `declines.jsonl`, with the time of the
    /// decline as `at`.
    pub fn append_decline(&self, decline: &Decline, at: Timestamp) -> Result<(), HubError> {
        #[derive(Serialize)]
        struct DeclineLine<'a> {
            #[serde(flatten)]
            decline: &'a Decline,
            at: Timestamp,
        }
        fs::create_dir_all(&self.folder).map_err(|source| HubError::File {
            path: self.folder.clone(),
            source,
        })?;
        let path = self.folder.join("declines.jsonl");
        let mut line = serde_json::to_string(&DeclineLine { decline, at })
            .expect("a decline always serializes");
        line.push('\n');
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| HubError::File {
                path: path.clone(),
                source,
            })?;
        file.write_all(line.as_bytes())
            .map_err(|source| HubError::File { path, source })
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
    /// for that file's own lock, never for `lock`, which a groom run
    /// holds for minutes.
    pub fn save_follow_ups(&self, notes: &[FollowUp]) -> Result<(), HubError> {
        if notes.is_empty() {
            return Ok(());
        }
        let _lock = self.lock_follow_ups()?;
        let mut lines = self.read_follow_ups()?;
        for note in notes {
            let is_new = lines.iter().all(|line| line.id != note.id);
            if is_new {
                lines.push(note.clone());
            }
        }
        self.write_follow_ups(&lines)
    }

    /// Returns the project's notes that no groom run has consumed, oldest
    /// first. A missing file reads as no notes. It takes no lock and
    /// writes no file.
    pub fn list_unconsumed_follow_ups(&self, project: &str) -> Result<Vec<FollowUp>, HubError> {
        let lines = self.read_follow_ups()?;
        let unconsumed = lines.into_iter().filter(|note| {
            let is_of_project = note.project == project;
            is_of_project && !note.consumed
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
            if ids.contains(&line.id) {
                line.consumed = true;
            }
        }
        self.write_follow_ups(&lines)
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
    /// missing file reads as no lines.
    fn read_follow_ups(&self) -> Result<Vec<FollowUp>, HubError> {
        let path = self.folder.join("follow-ups.jsonl");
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

    /// Replaces `follow-ups.jsonl` with these lines, one JSON object
    /// each. A reader sees the old file or the new one, never half.
    fn write_follow_ups(&self, lines: &[FollowUp]) -> Result<(), HubError> {
        let mut text = String::new();
        for line in lines {
            let json = serde_json::to_string(line).expect("a follow-up note always serializes");
            text.push_str(&json);
            text.push('\n');
        }
        write_file_whole(&self.folder.join("follow-ups.jsonl"), &text)
    }
}

/// The parts of a proposal that a person edits as card text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardText {
    pub title: String,
    pub context: String,
    pub acceptance_criteria: Vec<String>,
    pub checks: Vec<String>,
}

/// The Appendix heading of a proposal's checks. `card new --from`
/// accepts it as an Agent Notes part.
const CHECKS_HEADING: &str = "### Agent Notes on Acceptance Criteria";

/// The sections of card text an edit keeps, in lower case.
const KEPT_SECTIONS: [&str; 3] = ["context", "acceptance criteria", "appendix"];

/// Returns the proposal as card text, in the layout `card new --from`
/// and `card set --from` read. The evidence is left out, since it
/// is no part of a card.
///
/// ```text
/// ---
/// title: Retry failed uploads
/// ---
///
/// ## Context
///
/// - Uploads fail on a slow link.
///
/// ## Acceptance Criteria
///
/// - [ ] A failed upload retries.
///
/// ## Appendix
///
/// ### Agent Notes on Acceptance Criteria
///
/// - `cargo test upload`
/// ```
pub fn format_card_text(proposal: &Proposal) -> String {
    let criteria: Vec<String> = proposal
        .acceptance_criteria
        .iter()
        .map(|criterion| format!("- [ ] {criterion}\n"))
        .collect();
    let mut text = format!(
        "---\ntitle: {}\n---\n\n## Context\n\n{}\n\n## Acceptance Criteria\n\n{}",
        proposal.title,
        proposal.context.trim(),
        criteria.concat()
    );
    if proposal.checks.is_empty() {
        return text;
    }
    let checks: Vec<String> = proposal
        .checks
        .iter()
        .map(|check| format!("- `{check}`\n"))
        .collect();
    text.push_str("\n## Appendix\n\n");
    text.push_str(CHECKS_HEADING);
    text.push_str("\n\n");
    text.push_str(&checks.concat());
    text
}

/// Reads card text, as `format_card_text` writes it, back into the
/// parts an edit may change. A `- [x]` or `- [X]` criterion comes back
/// as an item with no tick.
///
/// # Errors
///
/// `HubError::NotDone` for text with no title, no Context or no
/// criterion, so a saved proposal can always be written to a card. Also
/// for text hub would drop, such as a line above `## Context` other than
/// the title and the `---` lines, a `## Notes` section or a line under
/// an Appendix part other than the checks, so an edit loses no words.
pub fn parse_card_text(text: &str) -> Result<CardText, HubError> {
    let mut title = String::new();
    let mut section = String::new();
    let mut is_in_checks_part = false;
    let mut context = Vec::new();
    let mut acceptance_criteria = Vec::new();
    let mut checks = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            section = heading.trim().to_ascii_lowercase();
            let is_kept_section = KEPT_SECTIONS.contains(&section.as_str());
            if !is_kept_section {
                return Err(refuse_dropped_line(line));
            }
            continue;
        }
        let is_kept = match section.as_str() {
            "" => {
                if let Some(value) = line.strip_prefix("title:") {
                    value.trim().clone_into(&mut title);
                }
                let is_title = line.starts_with("title:");
                let is_fence_or_blank = matches!(line.trim(), "" | "---");
                is_title || is_fence_or_blank
            }
            "context" => {
                context.push(line);
                true
            }
            "acceptance criteria" => add_item_line(&mut acceptance_criteria, line),
            _ => add_check_line(&mut checks, &mut is_in_checks_part, line),
        };
        if !is_kept {
            return Err(refuse_dropped_line(line));
        }
    }
    let context = context.join("\n").trim().to_owned();
    let has_no_title = title.is_empty();
    let has_no_context = context.is_empty();
    let has_no_criteria = acceptance_criteria.is_empty();
    if has_no_title || has_no_context || has_no_criteria {
        return Err(HubError::NotDone(
            "the file needs a title, a Context and Acceptance Criteria".to_owned(),
        ));
    }
    let checks = checks
        .iter()
        .map(|check| check.trim_matches('`').to_owned())
        .collect();
    Ok(CardText {
        title,
        context,
        acceptance_criteria,
        checks,
    })
}

/// Adds a `- ` line as a new item, and any other line with text to
/// the item before it, so an item of several lines stays whole. Returns
/// false for a line with text before the first item, which has no item
/// to join.
fn add_item_line(items: &mut Vec<String>, line: &str) -> bool {
    let bullet = ["- [ ] ", "- [x] ", "- [X] ", "- "]
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix));
    if let Some(item) = bullet {
        items.push(item.trim().to_owned());
        return true;
    }
    let is_blank = line.trim().is_empty();
    let Some(last) = items.last_mut() else {
        return is_blank;
    };
    if !is_blank {
        last.push('\n');
        last.push_str(line.trim_end());
    }
    true
}

/// Adds an Appendix line to the checks when it is under the checks
/// part. Returns false for a line hub would drop, such as the heading
/// of another part or a line under it.
fn add_check_line(checks: &mut Vec<String>, is_in_checks_part: &mut bool, line: &str) -> bool {
    if line.starts_with("### ") {
        *is_in_checks_part = line.trim().eq_ignore_ascii_case(CHECKS_HEADING);
        return *is_in_checks_part;
    }
    if *is_in_checks_part {
        return add_item_line(checks, line);
    }
    line.trim().is_empty()
}

/// The refusal of an edit whose file holds `line`, which hub cannot
/// keep in a proposal.
fn refuse_dropped_line(line: &str) -> HubError {
    HubError::NotDone(format!("hub would drop this line of the file: {line}"))
}

/// Reads the proposal in a store file, refusing a file not named for
/// the `id` it holds, since `remove` and `save` find a file by its ID.
fn parse_proposal_file(path: &Path, text: &str) -> Result<Proposal, HubError> {
    let proposal: Proposal =
        serde_json::from_str(text).map_err(|error| make_data_error(path, &error))?;
    let is_named_for_id = path
        .file_stem()
        .is_some_and(|stem| stem == proposal.id.as_str());
    if !is_named_for_id {
        let reason = format!("the file holds the id {}", proposal.id);
        return Err(HubError::File {
            path: path.to_owned(),
            source: io::Error::new(io::ErrorKind::InvalidData, reason),
        });
    }
    Ok(proposal)
}

/// Returns the error for a store file whose JSON the hub cannot read.
fn make_data_error(path: &Path, error: &serde_json::Error) -> HubError {
    HubError::File {
        path: path.to_owned(),
        source: io::Error::new(io::ErrorKind::InvalidData, error.to_string()),
    }
}
