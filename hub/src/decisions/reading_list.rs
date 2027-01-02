//! Keeps text and file artifacts waiting for user review.
//!
//! Artifacts live in `~/.local/state/pde/hub/artifacts.json`,
//! guarded by `artifacts.lock` so concurrent hubs and workers
//! never overwrite each other. Stdin-supplied text bodies sit in
//! `~/.local/state/pde/hub/artifacts/` under hub-assigned IDs.
//! Read `run_add_artifact`, `run_list_artifacts`,
//! `run_decide_artifact`, `run_show_artifact` and
//! `run_remove_artifact` first.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::{SignedDuration, Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use crate::board::snapshot;
use crate::external::cards::{CardKey, Cards, Stage};
use crate::sessions::{facts, hub_names};
use crate::shared::run_folder::{FileLock, take_file_lock, write_file_whole};
use crate::shared::{HubError, Outcome, Tools, format_columns};

/// Maximum size of one artifact in bytes, matching regent's cap.
pub const MAX_ARTIFACT_BYTES: usize = 2_000_000;

/// Maximum length of an artifact title in characters.
const MAX_TITLE_CHARS: usize = 120;

/// Maximum length of a kind label in characters.
const MAX_KIND_CHARS: usize = 12;

/// Approved artifacts older than this are pruned on store writes.
const APPROVED_PRUNE_DAYS: i64 = 30;

/// Subfolder under `state_folder` that owns the artifact store.
const HUB_FOLDER: &str = "hub";
const STORE_FILE: &str = "artifacts.json";
const LOCK_FILE: &str = "artifacts.lock";
const BODIES_FOLDER: &str = "artifacts";

/// User review decision recorded on an artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactDecisionKind {
    Approved,
    Rejected,
}

impl ArtifactDecisionKind {
    /// Returns the lowercase word printed in command output.
    fn as_word(self) -> &'static str {
        match self {
            ArtifactDecisionKind::Approved => "approved",
            ArtifactDecisionKind::Rejected => "rejected",
        }
    }
}

/// Input handed to `run_add_artifact`, either a file path or raw text.
pub enum ArtifactSource {
    File(PathBuf),
    Text(String),
}

/// Arguments for adding or updating one artifact.
pub struct AddArtifactRequest {
    pub source: ArtifactSource,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub card: Option<CardKey>,
}

/// Saved decision on one stored artifact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ArtifactDecision {
    state: ArtifactDecisionKind,
    at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    modified_ms: Option<i64>,
}

/// One record in `artifacts.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StoredArtifact {
    id: String,
    title: String,
    kind: String,
    path: PathBuf,
    stored: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    card: Option<CardKey>,
    created_at: Timestamp,
    updated_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decision: Option<ArtifactDecision>,
}

/// Whole file layout of `artifacts.json`.
#[derive(Debug, Serialize, Deserialize)]
struct ArtifactStoreFile {
    next_id: u64,
    artifacts: Vec<StoredArtifact>,
}

impl Default for ArtifactStoreFile {
    fn default() -> ArtifactStoreFile {
        ArtifactStoreFile {
            next_id: 1,
            artifacts: Vec::new(),
        }
    }
}

/// Who owns an artifact, a hub session or a worker session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ArtifactOwner {
    Hub,
    Worker,
}

/// Sibling part page linked from a markdown artifact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct ArtifactPart {
    title: String,
    path: PathBuf,
}

/// Live view of one artifact printed by `hub artifacts --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct ArtifactView {
    id: String,
    title: String,
    kind: String,
    path: PathBuf,
    stored: bool,
    session: Option<String>,
    owner: ArtifactOwner,
    card: Option<CardKey>,
    created_at: Timestamp,
    updated_at: Timestamp,
    modified_ms: Option<i64>,
    missing: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parts: Vec<ArtifactPart>,
    decision: Option<ArtifactDecision>,
    waiting: bool,
}

/// Top-level JSON wrapper printed by `hub artifacts --json`.
#[derive(Serialize)]
struct ArtifactListJson {
    own_session: Option<String>,
    artifacts: Vec<ArtifactView>,
}

/// Minimal view of `board-snapshot.json` used to validate title card
/// keys and retire artifacts of finished cards without running `card`.
#[derive(Default)]
struct SnapshotCards {
    all_keys: BTreeSet<CardKey>,
    open_keys: BTreeSet<CardKey>,
}

impl SnapshotCards {
    /// Reports whether the snapshot knows `key` and marks it done or
    /// dropped. Returns false when no snapshot exists or `key` is not in
    /// the snapshot.
    fn is_card_finished(&self, key: &CardKey) -> bool {
        let is_known = self.all_keys.contains(key);
        let is_open = self.open_keys.contains(key);
        is_known && !is_open
    }
}

/// Lists artifacts waiting on review, or every artifact with
/// `include_all`. Skips disk checks on approved or done-card entries
/// unless `include_all` is set.
///
/// # Errors
///
/// `HubError::File` when `artifacts.json` exists and cannot be read or
/// parsed.
pub fn run_list_artifacts(
    tools: &Tools<'_>,
    include_all: bool,
    as_json: bool,
) -> Result<Outcome, HubError> {
    let store = load_store(&find_store_path(tools.state_folder))?;
    let snapshot = load_snapshot_cards(tools.state_folder);
    let own_session = facts::find_own_agent(tools, tools.own_session)
        .ok()
        .map(|agent| agent.name);
    let mut views: Vec<ArtifactView> = store
        .artifacts
        .iter()
        .filter_map(|entry| {
            let is_done = is_entry_retired(entry, snapshot.as_ref());
            let is_approved = is_entry_approved(entry);
            let can_skip = !include_all && (is_done || is_approved);
            if can_skip {
                return None;
            }
            let view = build_artifact_view(entry, is_done);
            let keep = include_all || view.waiting;
            keep.then_some(view)
        })
        .collect();
    views.sort_by(compare_views_newest_first);
    if as_json {
        let payload = ArtifactListJson {
            own_session,
            artifacts: views,
        };
        let json = serde_json::to_string(&payload).expect("views serialize");
        return Ok(Outcome::from_line(json));
    }
    if views.is_empty() {
        let empty = if include_all {
            "no artifacts"
        } else {
            "no waiting artifacts"
        };
        return Ok(Outcome::from_line(empty));
    }
    Ok(Outcome {
        lines: format_artifact_table(&views, include_all),
    })
}

/// Adds a file or text artifact, or updates an existing match and
/// clears its decision so it waits on review again.
///
/// # Errors
///
/// `HubError::Usage` when stdin lacks `--title`, or when `--title` or
/// `--kind` is invalid. `HubError::NotDone` when `--card` is done or
/// dropped, or when a file is missing, is not a regular file, is empty,
/// exceeds `MAX_ARTIFACT_BYTES` or is not valid UTF-8 text without NUL
/// bytes. `HubError::File` on store I/O or parse errors.
pub fn run_add_artifact(
    tools: &Tools<'_>,
    request: &AddArtifactRequest,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let explicit_kind = match &request.kind {
        Some(raw) => Some(parse_kind(raw)?),
        None => None,
    };
    let explicit_title = match &request.title {
        Some(raw) => Some(clean_title(raw)?),
        None => None,
    };
    let session = facts::find_own_agent(tools, tools.own_session)
        .ok()
        .map(|agent| agent.name);
    let snapshot = load_snapshot_cards(tools.state_folder);
    if let Some(card) = request.card.as_ref() {
        check_card_is_open(tools.cards, snapshot.as_ref(), card)?;
    }
    let context = AddContext {
        state_folder: tools.state_folder,
        explicit_title,
        explicit_kind,
        explicit_card: request.card.as_ref(),
        session,
        snapshot: snapshot.as_ref(),
        at: now.timestamp(),
    };
    match &request.source {
        ArtifactSource::File(path) => add_file_artifact(path, context),
        ArtifactSource::Text(text) => add_text_artifact(text, context),
    }
}

/// Prints the text of artifact `id` line by line.
///
/// # Errors
///
/// `HubError::NotDone` when no artifact holds `id`, or when its file is
/// missing, over `MAX_ARTIFACT_BYTES`, or not valid UTF-8 text.
/// `HubError::File` on store read or parse errors.
pub fn run_show_artifact(tools: &Tools<'_>, id: &str) -> Result<Outcome, HubError> {
    let store = load_store(&find_store_path(tools.state_folder))?;
    let entry = find_entry(&store.artifacts, id)?;
    let text = read_checked_text(&entry.path)?;
    Ok(Outcome {
        lines: text.lines().map(str::to_owned).collect(),
    })
}

/// Records `decision` on artifact `id` under `artifacts.lock` so
/// concurrent hubs never overwrite each other's decisions.
///
/// # Errors
///
/// `HubError::NotDone` when no artifact holds `id`. `HubError::File` on
/// lock, read, parse or write failures.
pub fn run_decide_artifact(
    tools: &Tools<'_>,
    id: &str,
    decision: ArtifactDecisionKind,
    modified_ms: Option<i64>,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let _lock = lock_store(tools.state_folder)?;
    let store_path = find_store_path(tools.state_folder);
    let mut store = load_store(&store_path)?;
    let entry = find_entry_mut(&mut store.artifacts, id)?;
    let recorded_modified = modified_ms.or_else(|| read_entry_modified_ms(entry));
    entry.decision = Some(ArtifactDecision {
        state: decision,
        at: now.timestamp(),
        modified_ms: recorded_modified,
    });
    let line = format!("{} {}: {}", entry.id, decision.as_word(), entry.title);
    prune_old_approved(tools.state_folder, &mut store, now.timestamp());
    save_store(&store_path, &store)?;
    Ok(Outcome::from_line(line))
}

/// Removes artifact `id` from the store, and deletes its body file when
/// `hub` created that body from standard input.
///
/// # Errors
///
/// `HubError::NotDone` when no artifact holds `id`. `HubError::File` on
/// lock, read, parse or write failures.
pub fn run_remove_artifact(tools: &Tools<'_>, id: &str) -> Result<Outcome, HubError> {
    let _lock = lock_store(tools.state_folder)?;
    let store_path = find_store_path(tools.state_folder);
    let mut store = load_store(&store_path)?;
    let position = store
        .artifacts
        .iter()
        .position(|entry| entry.id == id)
        .ok_or_else(|| make_missing_id_error(id))?;
    let removed = store.artifacts.remove(position);
    save_store(&store_path, &store)?;
    if removed.stored {
        remove_stored_body(tools.state_folder, &removed.path);
    }
    Ok(Outcome::from_line(format!(
        "removed {}: {}",
        removed.id, removed.title
    )))
}

/// Shared inputs resolved before adding a file or stdin artifact.
struct AddContext<'a> {
    state_folder: &'a Path,
    explicit_title: Option<String>,
    explicit_kind: Option<String>,
    explicit_card: Option<&'a CardKey>,
    session: Option<String>,
    snapshot: Option<&'a SnapshotCards>,
    at: Timestamp,
}

/// Adds or updates a file-backed artifact after validating the file.
fn add_file_artifact(path: &Path, context: AddContext<'_>) -> Result<Outcome, HubError> {
    let resolved = check_file_source(path)?;
    let title = match &context.explicit_title {
        Some(given) => given.clone(),
        None => infer_file_title(&resolved)?,
    };
    let kind = match &context.explicit_kind {
        Some(given) => given.clone(),
        None => infer_file_kind(&resolved).to_owned(),
    };
    let inferred_card = infer_card_key(
        context.explicit_card,
        context.session.as_deref(),
        &title,
        context.snapshot,
    );
    let _lock = lock_store(context.state_folder)?;
    let store_path = find_store_path(context.state_folder);
    let mut store = load_store(&store_path)?;
    prune_old_approved(context.state_folder, &mut store, context.at);
    let existing = store.artifacts.iter_mut().find(|entry| {
        let is_file_backed = !entry.stored;
        let same_path = entry.path == resolved;
        is_file_backed && same_path
    });
    if let Some(entry) = existing {
        if let Some(given_title) = context.explicit_title.clone() {
            entry.title = given_title;
        }
        if let Some(given_kind) = context.explicit_kind.clone() {
            entry.kind = given_kind;
        }
        let cleared = apply_updated_metadata(entry, &context, inferred_card);
        let line = format_updated_line(entry, cleared.as_ref());
        save_store(&store_path, &store)?;
        return Ok(Outcome::from_line(line));
    }
    let id = take_next_id(&mut store);
    let line = format!("added {id}: {title}");
    store.artifacts.push(StoredArtifact {
        id,
        title,
        kind,
        path: resolved,
        stored: false,
        session: context.session,
        card: inferred_card,
        created_at: context.at,
        updated_at: context.at,
        decision: None,
    });
    save_store(&store_path, &store)?;
    Ok(Outcome::from_line(line))
}

/// Adds or updates a stdin-backed artifact and writes its body file.
fn add_text_artifact(text: &str, context: AddContext<'_>) -> Result<Outcome, HubError> {
    let Some(title) = context.explicit_title.clone() else {
        return Err(HubError::Usage(
            "pass --title when reading artifact text from standard input".to_owned(),
        ));
    };
    check_text_content(text, "artifact")?;
    let kind = context
        .explicit_kind
        .clone()
        .unwrap_or_else(|| "text".to_owned());
    let inferred_card = infer_card_key(
        context.explicit_card,
        context.session.as_deref(),
        &title,
        context.snapshot,
    );
    let _lock = lock_store(context.state_folder)?;
    let store_path = find_store_path(context.state_folder);
    let bodies_folder = find_bodies_folder(context.state_folder);
    fs::create_dir_all(&bodies_folder).map_err(|source| HubError::File {
        path: bodies_folder.clone(),
        source,
    })?;
    let mut store = load_store(&store_path)?;
    prune_old_approved(context.state_folder, &mut store, context.at);
    let existing = store.artifacts.iter_mut().find(|entry| {
        let same_session = entry.session == context.session;
        let same_title = entry.title == title;
        entry.stored && same_session && same_title
    });
    if let Some(entry) = existing {
        if let Some(given_kind) = context.explicit_kind.clone() {
            entry.kind = given_kind;
        }
        let body_path = build_body_path(&bodies_folder, &entry.id, &entry.kind);
        write_file_whole(&body_path, text)?;
        if entry.path != body_path {
            remove_stored_body(context.state_folder, &entry.path);
            entry.path = body_path;
        }
        let cleared = apply_updated_metadata(entry, &context, inferred_card);
        let line = format_updated_line(entry, cleared.as_ref());
        save_store(&store_path, &store)?;
        return Ok(Outcome::from_line(line));
    }
    let id = take_next_id(&mut store);
    let body_path = build_body_path(&bodies_folder, &id, &kind);
    write_file_whole(&body_path, text)?;
    let line = format!("added {id}: {title}");
    store.artifacts.push(StoredArtifact {
        id,
        title,
        kind,
        path: body_path,
        stored: true,
        session: context.session,
        card: inferred_card,
        created_at: context.at,
        updated_at: context.at,
        decision: None,
    });
    save_store(&store_path, &store)?;
    Ok(Outcome::from_line(line))
}

/// Applies card, session, timestamp and waiting reset on an upsert.
/// Clears a stored card that `board-snapshot.json` marks finished when
/// re-added without `--card`, returning the cleared key for the output
/// line.
fn apply_updated_metadata(
    entry: &mut StoredArtifact,
    context: &AddContext<'_>,
    inferred_card: Option<CardKey>,
) -> Option<CardKey> {
    let mut cleared = None;
    if let Some(card) = context.explicit_card {
        entry.card = Some(card.clone());
    } else {
        let has_closed_card = entry
            .card
            .as_ref()
            .is_some_and(|card| context.snapshot.is_some_and(|b| b.is_card_finished(card)));
        if has_closed_card {
            cleared = entry.card.take();
            entry.card = inferred_card;
        } else if entry.card.is_none() {
            entry.card = inferred_card;
        }
    }
    if context.session.is_some() {
        entry.session = context.session.clone();
    }
    entry.updated_at = context.at;
    entry.decision = None;
    cleared
}

/// Formats the `updated` output line, noting when a closed card was
/// cleared on re-add.
fn format_updated_line(entry: &StoredArtifact, cleared_card: Option<&CardKey>) -> String {
    match cleared_card {
        Some(card) => format!(
            "updated {}: {} (cleared closed card {})",
            entry.id,
            entry.title,
            card.as_str()
        ),
        None => format!("updated {}: {}", entry.id, entry.title),
    }
}

/// Drops entries approved more than `APPROVED_PRUNE_DAYS` ago and
/// removes any stored body files they owned.
fn prune_old_approved(state_folder: &Path, store: &mut ArtifactStoreFile, now: Timestamp) {
    let max_age = SignedDuration::from_hours(APPROVED_PRUNE_DAYS * 24);
    let mut removed_bodies = Vec::new();
    store.artifacts.retain(|entry| {
        let is_expired_approval = entry.decision.as_ref().is_some_and(|decision| {
            let is_approved = decision.state == ArtifactDecisionKind::Approved;
            let age = now.duration_since(decision.at);
            let is_old = age >= max_age;
            is_approved && is_old
        });
        if is_expired_approval && entry.stored {
            removed_bodies.push(entry.path.clone());
        }
        !is_expired_approval
    });
    for path in removed_bodies {
        remove_stored_body(state_folder, &path);
    }
}

/// Validates that `path` is a readable UTF-8 text file within the size
/// cap and returns its resolved path.
fn check_file_source(path: &Path) -> Result<PathBuf, HubError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(HubError::NotDone(format!(
                "no such file: {}",
                path.display()
            )));
        }
        Err(source) => {
            return Err(HubError::File {
                path: path.to_owned(),
                source,
            });
        }
    };
    if !metadata.is_file() {
        return Err(HubError::NotDone(format!("not a file: {}", path.display())));
    }
    let is_too_large = metadata.len() > MAX_ARTIFACT_BYTES as u64;
    if is_too_large {
        return Err(HubError::NotDone(format!(
            "{} is over 2 MB; pass a smaller excerpt",
            path.display()
        )));
    }
    let resolved = fs::canonicalize(path).map_err(|source| HubError::File {
        path: path.to_owned(),
        source,
    })?;
    let _ = read_checked_text(&resolved)?;
    Ok(resolved)
}

/// Reads a file up to `MAX_ARTIFACT_BYTES` and checks that it holds
/// non-empty UTF-8 text with no NUL bytes.
fn read_checked_text(path: &Path) -> Result<String, HubError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(HubError::NotDone(format!(
                "no such file: {}",
                path.display()
            )));
        }
        Err(source) => {
            return Err(HubError::File {
                path: path.to_owned(),
                source,
            });
        }
    };
    let mut bytes = Vec::new();
    let limit = (MAX_ARTIFACT_BYTES + 1) as u64;
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|source| HubError::File {
            path: path.to_owned(),
            source,
        })?;
    let name = path.display().to_string();
    if bytes.len() > MAX_ARTIFACT_BYTES {
        return Err(HubError::NotDone(format!(
            "{name} is over 2 MB; pass a smaller excerpt"
        )));
    }
    if bytes.contains(&0) {
        return Err(HubError::NotDone(format!("{name} is not plain UTF-8 text")));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| HubError::NotDone(format!("{name} is not plain UTF-8 text")))?;
    check_text_content(&text, &name)?;
    Ok(text)
}

/// Checks size, NUL bytes and non-emptiness for UTF-8 artifact text.
fn check_text_content(text: &str, label: &str) -> Result<(), HubError> {
    if text.len() > MAX_ARTIFACT_BYTES {
        return Err(HubError::NotDone(format!(
            "{label} is over 2 MB; pass a smaller excerpt"
        )));
    }
    if text.as_bytes().contains(&0) {
        return Err(HubError::NotDone(format!(
            "{label} is not plain UTF-8 text"
        )));
    }
    if text.trim().is_empty() {
        return Err(HubError::NotDone(format!(
            "{label} text is empty; nothing added"
        )));
    }
    Ok(())
}

/// Trims and normalizes whitespace in a title, rejecting control
/// characters, empty values or values over `MAX_TITLE_CHARS`.
fn clean_title(raw: &str) -> Result<String, HubError> {
    if raw.chars().any(char::is_control) {
        return Err(HubError::Usage(
            "title cannot hold control characters".to_owned(),
        ));
    }
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return Err(HubError::Usage("title cannot be empty".to_owned()));
    }
    if collapsed.chars().count() > MAX_TITLE_CHARS {
        return Err(HubError::Usage(format!(
            "title must be at most {MAX_TITLE_CHARS} characters"
        )));
    }
    Ok(collapsed)
}

/// Validates and lowercases a kind tag such as `plan`, `diff`, `pr` or
/// `card`.
fn parse_kind(raw: &str) -> Result<String, HubError> {
    let lowered = raw.trim().to_ascii_lowercase();
    let mut chars = lowered.chars();
    let starts_letter = chars.next().is_some_and(|first| first.is_ascii_lowercase());
    let rest_allowed = chars.all(|character| {
        let is_letter = character.is_ascii_lowercase();
        let is_digit = character.is_ascii_digit();
        let is_hyphen = character == '-';
        is_letter || is_digit || is_hyphen
    });
    let fits_limit = lowered.len() <= MAX_KIND_CHARS;
    if starts_letter && rest_allowed && fits_limit {
        Ok(lowered)
    } else {
        Err(HubError::Usage(
            "kind must be 1 to 12 lowercase letters, digits or hyphens, such as plan, diff, pr or card"
                .to_owned(),
        ))
    }
}

/// Derives a clean default title from a file's stem or name.
fn infer_file_title(path: &Path) -> Result<String, HubError> {
    let raw = path
        .file_stem()
        .or_else(|| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let truncated: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect();
    clean_title(&truncated)
}

/// Picks a forgiving default kind from a file's extension.
fn infer_file_kind(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("diff" | "patch") => "diff",
        Some("md" | "markdown") => "doc",
        _ => "text",
    }
}

/// Picks the body file extension for a stdin artifact from its kind.
fn pick_body_extension(kind: &str) -> &'static str {
    match kind {
        "diff" => "diff",
        "plan" | "doc" | "design" | "research" | "card" | "pr" => "md",
        _ => "txt",
    }
}

/// Refuses an explicit `--card` that `board-snapshot.json` marks
/// finished or `cards` marks `done` or `dropped`, naming the stage so
/// `/artifacts` never hides a newly added item at once.
fn check_card_is_open(
    cards: &dyn Cards,
    snapshot: Option<&SnapshotCards>,
    card: &CardKey,
) -> Result<(), HubError> {
    let is_finished = snapshot.is_some_and(|board| board.is_card_finished(card));
    let closed_stage = read_closed_stage(cards, card);
    let stage = match (is_finished, closed_stage) {
        (_, Some(stage)) => stage,
        (true, None) => "done or dropped",
        (false, None) => return Ok(()),
    };
    Err(HubError::NotDone(format!(
        "card {} is {stage}, so /artifacts would hide it; drop --card to add it without a card",
        card.as_str()
    )))
}

/// Returns `"done"` or `"dropped"` when `cards` reports a closed stage,
/// or `None` when `cards` reports an open stage or cannot read `card`.
fn read_closed_stage(cards: &dyn Cards, card: &CardKey) -> Option<&'static str> {
    let note = cards.read_card(card).ok()?;
    match note.stage {
        Some(Stage::Done) => Some(Stage::Done.as_str()),
        Some(Stage::Dropped) => Some(Stage::Dropped.as_str()),
        _ => None,
    }
}

/// Resolves an open card key from `--card`, the caller's session name,
/// or a title key verified against `board-snapshot.json`. Cards that
/// `board-snapshot.json` marks finished are never inferred so dropping
/// `--card` adds a visible artifact.
fn infer_card_key(
    explicit: Option<&CardKey>,
    session: Option<&str>,
    title: &str,
    snapshot: Option<&SnapshotCards>,
) -> Option<CardKey> {
    if let Some(card) = explicit {
        return Some(card.clone());
    }
    let from_session = session
        .and_then(CardKey::find_in_name)
        .filter(|key| snapshot.is_none_or(|board| board.open_keys.contains(key)));
    if from_session.is_some() {
        return from_session;
    }
    snapshot
        .and_then(|board| CardKey::find_in_name(title).filter(|key| board.open_keys.contains(key)))
}

/// Reads known and open card keys from `board-snapshot.json` via
/// `board::snapshot`, returning `None` when the file is missing or
/// unreadable.
fn load_snapshot_cards(state_folder: &Path) -> Option<SnapshotCards> {
    let reading = snapshot::load_snapshot(state_folder)?;
    let open_keys = reading.cards.into_iter().map(|card| card.key).collect();
    Some(SnapshotCards {
        all_keys: reading.card_keys,
        open_keys,
    })
}

/// Reports whether `entry` already holds an approval decision.
fn is_entry_approved(entry: &StoredArtifact) -> bool {
    entry
        .decision
        .as_ref()
        .is_some_and(|decision| decision.state == ArtifactDecisionKind::Approved)
}

/// Reports whether `entry` belongs to a card that `board-snapshot.json`
/// marks done or dropped.
fn is_entry_retired(entry: &StoredArtifact, snapshot: Option<&SnapshotCards>) -> bool {
    let Some(card) = entry.card.as_ref() else {
        return false;
    };
    snapshot.is_some_and(|board| board.is_card_finished(card))
}

/// Builds the live view of one stored artifact, checking its file,
/// sibling part pages and waiting state.
fn build_artifact_view(entry: &StoredArtifact, card_finished: bool) -> ArtifactView {
    let owner = match entry.session.as_deref() {
        None => ArtifactOwner::Hub,
        Some(name) if hub_names::is_hub_name(name) => ArtifactOwner::Hub,
        Some(_) => ArtifactOwner::Worker,
    };
    let (modified_ms, missing, parts) = inspect_artifact_file(entry);
    let waiting = !card_finished && is_artifact_waiting(entry.decision.as_ref(), modified_ms);
    ArtifactView {
        id: entry.id.clone(),
        title: entry.title.clone(),
        kind: entry.kind.clone(),
        path: entry.path.clone(),
        stored: entry.stored,
        session: entry.session.clone(),
        owner,
        card: entry.card.clone(),
        created_at: entry.created_at,
        updated_at: entry.updated_at,
        modified_ms,
        missing,
        parts,
        decision: entry.decision.clone(),
        waiting,
    }
}

/// Inspects an artifact's file and any linked sibling part pages.
fn inspect_artifact_file(
    entry: &StoredArtifact,
) -> (Option<i64>, Option<String>, Vec<ArtifactPart>) {
    match fs::metadata(&entry.path) {
        Ok(metadata) if metadata.is_file() => {
            let parts = find_linked_parts(entry);
            let modified_ms = find_newest_modified_ms(&entry.path, &parts);
            (modified_ms, None, parts)
        }
        Ok(_) => (None, Some("not a file".to_owned()), Vec::new()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            (None, Some("file not found".to_owned()), Vec::new())
        }
        Err(error) => (None, Some(error.to_string()), Vec::new()),
    }
}

/// Finds `<stem> - <part>.md` sibling pages beside a file-backed
/// markdown artifact when the main page links at least one of them.
fn find_linked_parts(entry: &StoredArtifact) -> Vec<ArtifactPart> {
    if entry.stored {
        return Vec::new();
    }
    let is_markdown = entry
        .path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
    if !is_markdown {
        return Vec::new();
    }
    let Some(folder) = entry.path.parent() else {
        return Vec::new();
    };
    let Some(stem) = entry.path.file_stem().and_then(|value| value.to_str()) else {
        return Vec::new();
    };
    let prefix = format!("{stem} - ");
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    for item in entries.flatten() {
        let path = item.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let has_prefix = name.starts_with(&prefix);
        let is_md = name.ends_with(".md");
        if has_prefix && is_md {
            let part_stem = name.trim_end_matches(".md").to_owned();
            candidates.push((part_stem, path));
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }
    let Ok(main_text) = fs::read_to_string(&entry.path) else {
        return Vec::new();
    };
    let link_position = |part_stem: &str| main_text.find(&format!("[[{part_stem}"));
    let any_linked = candidates
        .iter()
        .any(|(part_stem, _)| link_position(part_stem).is_some());
    if !any_linked {
        return Vec::new();
    }
    candidates.sort_by(|left, right| {
        let left_at = link_position(&left.0).unwrap_or(usize::MAX);
        let right_at = link_position(&right.0).unwrap_or(usize::MAX);
        left_at.cmp(&right_at).then_with(|| left.0.cmp(&right.0))
    });
    candidates
        .into_iter()
        .map(|(part_stem, path)| {
            let short_title = part_stem
                .strip_prefix(&prefix)
                .unwrap_or(&part_stem)
                .to_owned();
            ArtifactPart {
                title: short_title,
                path,
            }
        })
        .collect()
}

/// Returns the newest modification time in ms across `main_path` and
/// `parts`, or `None` when none can be read.
fn find_newest_modified_ms(main_path: &Path, parts: &[ArtifactPart]) -> Option<i64> {
    std::iter::once(main_path)
        .chain(parts.iter().map(|part| part.path.as_path()))
        .filter_map(read_modified_ms)
        .max()
}

/// Reads the live newest modification time for `entry` and its parts.
fn read_entry_modified_ms(entry: &StoredArtifact) -> Option<i64> {
    let parts = find_linked_parts(entry);
    find_newest_modified_ms(&entry.path, &parts)
}

/// Reads one file's modification time in milliseconds since 1970.
fn read_modified_ms(path: &Path) -> Option<i64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let since_epoch = modified.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    i64::try_from(since_epoch.as_millis()).ok()
}

/// Reports whether an artifact still waits on the user's review. An
/// approval covers it until re-added; a rejection covers it until its
/// file changes.
fn is_artifact_waiting(decision: Option<&ArtifactDecision>, modified_ms: Option<i64>) -> bool {
    let Some(saved) = decision else {
        return true;
    };
    match saved.state {
        ArtifactDecisionKind::Approved => false,
        ArtifactDecisionKind::Rejected => match (modified_ms, saved.modified_ms) {
            (Some(current), Some(recorded)) => current != recorded,
            _ => false,
        },
    }
}

/// Orders views with readable files newest first and missing files
/// last, breaking ties by `updated_at` and numeric ID descending.
fn compare_views_newest_first(left: &ArtifactView, right: &ArtifactView) -> Ordering {
    let left_missing = left.missing.is_some();
    let right_missing = right.missing.is_some();
    left_missing
        .cmp(&right_missing)
        .then_with(|| {
            let left_time = left
                .modified_ms
                .unwrap_or_else(|| left.updated_at.as_millisecond());
            let right_time = right
                .modified_ms
                .unwrap_or_else(|| right.updated_at.as_millisecond());
            right_time.cmp(&left_time)
        })
        .then_with(|| right.updated_at.cmp(&left.updated_at))
        .then_with(|| parse_id_number(&right.id).cmp(&parse_id_number(&left.id)))
}

/// Formats views into aligned columns for human terminal output.
fn format_artifact_table(views: &[ArtifactView], include_all: bool) -> Vec<String> {
    if include_all {
        let mut table = vec![[
            "ID".to_owned(),
            "STATE".to_owned(),
            "KIND".to_owned(),
            "SESSION".to_owned(),
            "TITLE".to_owned(),
        ]];
        for view in views {
            let state = describe_view_state(view).to_owned();
            let session = view.session.as_deref().unwrap_or("hub").to_owned();
            table.push([
                view.id.clone(),
                state,
                view.kind.clone(),
                session,
                view.title.clone(),
            ]);
        }
        format_columns(&table)
    } else {
        let mut table = vec![[
            "ID".to_owned(),
            "KIND".to_owned(),
            "SESSION".to_owned(),
            "TITLE".to_owned(),
        ]];
        for view in views {
            let session = view.session.as_deref().unwrap_or("hub").to_owned();
            table.push([
                view.id.clone(),
                view.kind.clone(),
                session,
                view.title.clone(),
            ]);
        }
        format_columns(&table)
    }
}

/// Returns the short state label shown by `hub artifacts --all`.
fn describe_view_state(view: &ArtifactView) -> &'static str {
    if view.missing.is_some() {
        return "missing";
    }
    if view.waiting {
        return "waiting";
    }
    match view.decision.as_ref().map(|decision| decision.state) {
        Some(ArtifactDecisionKind::Approved) => "approved",
        Some(ArtifactDecisionKind::Rejected) => "rejected",
        None => "done",
    }
}

/// Allocates the next monotonic artifact ID such as `a1`.
fn take_next_id(store: &mut ArtifactStoreFile) -> String {
    let number = store.next_id.max(1);
    store.next_id = number + 1;
    format!("a{number}")
}

/// Extracts the numeric suffix from an artifact ID for sorting.
fn parse_id_number(id: &str) -> u64 {
    id.strip_prefix('a')
        .and_then(|digits| digits.parse::<u64>().ok())
        .unwrap_or(0)
}

/// Finds an artifact by `id` or returns a repair error naming the list
/// command.
fn find_entry<'a>(
    artifacts: &'a [StoredArtifact],
    id: &str,
) -> Result<&'a StoredArtifact, HubError> {
    artifacts
        .iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| make_missing_id_error(id))
}

/// Finds a mutable artifact by `id` or returns a repair error.
fn find_entry_mut<'a>(
    artifacts: &'a mut [StoredArtifact],
    id: &str,
) -> Result<&'a mut StoredArtifact, HubError> {
    artifacts
        .iter_mut()
        .find(|entry| entry.id == id)
        .ok_or_else(|| make_missing_id_error(id))
}

/// Builds the error for an unknown artifact ID.
fn make_missing_id_error(id: &str) -> HubError {
    HubError::NotDone(format!(
        "no artifact {id}; run hub artifacts --all to list IDs"
    ))
}

/// Builds the body file path inside `bodies_folder` from a hub-owned ID
/// and kind extension.
fn build_body_path(bodies_folder: &Path, id: &str, kind: &str) -> PathBuf {
    bodies_folder.join(format!("{id}.{}", pick_body_extension(kind)))
}

/// Removes a stored body file only when it lives inside the hub's own
/// bodies folder.
fn remove_stored_body(state_folder: &Path, path: &Path) {
    let bodies_folder = find_bodies_folder(state_folder);
    if path.starts_with(&bodies_folder) {
        let _ = fs::remove_file(path);
    }
}

/// Returns `~/.local/state/pde/hub/artifacts.json`.
fn find_store_path(state_folder: &Path) -> PathBuf {
    state_folder.join(HUB_FOLDER).join(STORE_FILE)
}

/// Returns `~/.local/state/pde/hub/artifacts`.
fn find_bodies_folder(state_folder: &Path) -> PathBuf {
    state_folder.join(HUB_FOLDER).join(BODIES_FOLDER)
}

/// Acquires `artifacts.lock`, creating the hub state folder if needed.
fn lock_store(state_folder: &Path) -> Result<FileLock, HubError> {
    let folder = state_folder.join(HUB_FOLDER);
    fs::create_dir_all(&folder).map_err(|source| HubError::File {
        path: folder.clone(),
        source,
    })?;
    take_file_lock(&folder.join(LOCK_FILE))
}

/// Loads `artifacts.json`, returning an empty store when it does not
/// exist yet.
fn load_store(path: &Path) -> Result<ArtifactStoreFile, HubError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(ArtifactStoreFile::default());
        }
        Err(source) => {
            return Err(HubError::File {
                path: path.to_owned(),
                source,
            });
        }
    };
    serde_json::from_str(&text).map_err(|error| HubError::File {
        path: path.to_owned(),
        source: io::Error::new(io::ErrorKind::InvalidData, error.to_string()),
    })
}

/// Writes `artifacts.json` atomically so readers never see a half file.
fn save_store(path: &Path, store: &ArtifactStoreFile) -> Result<(), HubError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| HubError::File {
            path: parent.to_owned(),
            source,
        })?;
    }
    let mut text = serde_json::to_string_pretty(store).expect("artifact store always serializes");
    text.push('\n');
    write_file_whole(path, &text)
}
