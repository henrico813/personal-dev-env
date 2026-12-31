//! Keeps one gate record per card in the hub's state folder.
//! The record is `gates/<KEY>.json`, which `hub gate` reads before a
//! card moves to in-review. Every change goes through
//! `update_gate_record`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::HubError;
use super::events::{CheckRun, ReviewVerdict};
use super::run_folder;
use crate::external::cards::CardKey;

/// The most correction rounds a card gets before the user steps in.
pub(crate) const MAX_CORRECTION_ROUNDS: u8 = 2;

/// What `gates/<KEY>.json` holds. A field missing from the file, such
/// as one an older hub never wrote, reads as its default.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct GateRecord {
    /// The sessions that built the card. None of them may review it.
    pub workers: Vec<String>,
    /// The linked worktree of the first verify.
    pub worktree: Option<PathBuf>,
    pub verify: Option<VerifyRecord>,
    pub review: Option<ReviewRecord>,
    /// The review before `review`, for the progress rule.
    pub previous_review: Option<ReviewRecord>,
    pub correction_rounds: u8,
    pub override_note: Option<OverrideNote>,
    /// When `hub answer` last moved a question of the card to Decisions.
    pub answered_at: Option<Timestamp>,
}

/// The newest `hub gate verify`, with the commit and tree it ran on.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct VerifyRecord {
    pub commit_sha: String,
    pub tree_hash: String,
    pub checks: Vec<CheckRun>,
    /// True only when every check exited 0 and `HEAD` did not move.
    pub passed: bool,
    pub at: Timestamp,
}

/// A reviewer's verdict on one commit. `at` is the time of the report
/// it came from, so one report counts once.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ReviewRecord {
    pub session: String,
    pub verdict: ReviewVerdict,
    pub commit: String,
    pub tree_hash: String,
    pub p0: u32,
    pub p1: u32,
    pub at: Timestamp,
}

/// Why `hub gate promote --override-reason` moved a card past the gate.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct OverrideNote {
    pub reason: String,
    pub by: String,
    pub at: Timestamp,
}

/// What `find_gate_record` found for a card.
#[derive(Debug)]
pub(crate) enum GateRead {
    Missing,
    Found(Box<GateRecord>),
    /// The file is there but does not parse.
    Broken(PathBuf),
}

/// Returns `hub/gates` in the state folder, which holds every record,
/// each card's check log and the one `lock`.
pub(crate) fn find_gates_folder(state_folder: &Path) -> PathBuf {
    state_folder.join("hub/gates")
}

/// Returns `gates/<KEY>.log`, the output of the card's newest verify.
pub(crate) fn find_check_log(state_folder: &Path, key: &CardKey) -> PathBuf {
    find_gates_folder(state_folder).join(format!("{}.log", key.as_str()))
}

/// Reads KEY's record with no lock, since a lock would make the folder.
pub(crate) fn find_gate_record(state_folder: &Path, key: &CardKey) -> Result<GateRead, HubError> {
    let path = make_record_path(state_folder, key);
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(record) => Ok(GateRead::Found(Box::new(record))),
            Err(_) => Ok(GateRead::Broken(path)),
        },
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(GateRead::Missing),
        Err(source) => Err(HubError::File { path, source }),
    }
}

/// Reads KEY's record under the folder's lock, lets `change` edit it,
/// and writes it back whole. `change` gets `None` when the card has no
/// record. When it leaves `None`, nothing is written.
///
/// Every writer comes here, so two writers never drop each other's
/// fields. A record that does not parse is refused with its path.
pub(crate) fn update_gate_record<T>(
    state_folder: &Path,
    key: &CardKey,
    change: impl FnOnce(&mut Option<GateRecord>) -> Result<T, HubError>,
) -> Result<T, HubError> {
    let folder = find_gates_folder(state_folder);
    fs::create_dir_all(&folder).map_err(|source| HubError::File {
        path: folder.clone(),
        source,
    })?;
    // One lock for the folder, since `write_file_whole` replaces the
    // record by rename and a lock on the record itself would be lost.
    let _lock = run_folder::take_file_lock(&folder.join("lock"))?;
    let mut record = match find_gate_record(state_folder, key)? {
        GateRead::Missing => None,
        GateRead::Found(record) => Some(*record),
        GateRead::Broken(path) => {
            return Err(HubError::NotDone(format!(
                "gate record does not parse\n{}",
                path.display()
            )));
        }
    };
    let result = change(&mut record)?;
    if let Some(record) = &record {
        let path = make_record_path(state_folder, key);
        let text = serde_json::to_string_pretty(record).map_err(|error| HubError::File {
            path: path.clone(),
            source: error.into(),
        })?;
        run_folder::write_file_whole(&path, &text)?;
    }
    Ok(result)
}

/// Removes KEY's record and check log under the folder's lock, and
/// leaves the lock file. A missing file is not an error.
pub(crate) fn delete_gate_record(state_folder: &Path, key: &CardKey) -> Result<(), HubError> {
    let folder = find_gates_folder(state_folder);
    if !folder.is_dir() {
        return Ok(());
    }
    let _lock = run_folder::take_file_lock(&folder.join("lock"))?;
    for path in [
        make_record_path(state_folder, key),
        find_check_log(state_folder, key),
    ] {
        match fs::remove_file(&path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                return Err(HubError::File { path, source });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Saves AT as the time `hub answer` moved a question of KEY to
/// Decisions. A card with no record is left alone, and no lock file is
/// made for it.
pub(crate) fn save_answer_time(
    state_folder: &Path,
    key: &CardKey,
    at: Timestamp,
) -> Result<(), HubError> {
    if let GateRead::Missing = find_gate_record(state_folder, key)? {
        return Ok(());
    }
    update_gate_record(state_folder, key, |record| {
        if let Some(record) = record {
            record.answered_at = Some(at);
        }
        Ok(())
    })
}

/// True when the newest review asks for changes and the fix loop must
/// end. The card used its rounds, or the review before it saw the same
/// tree with the same `p0` and `p1`, so the fix made no progress.
/// `hub gate review` and the board both ask this.
pub(crate) fn is_at_correction_limit(record: &GateRecord) -> bool {
    let Some(review) = &record.review else {
        return false;
    };
    if review.verdict != ReviewVerdict::ChangesRequested {
        return false;
    }
    if record.correction_rounds >= MAX_CORRECTION_ROUNDS {
        return true;
    }
    record.previous_review.as_ref().is_some_and(|previous| {
        let same_tree = previous.tree_hash == review.tree_hash;
        let same_counts = previous.p0 == review.p0 && previous.p1 == review.p1;
        same_tree && same_counts
    })
}

/// Returns `gates/<KEY>.json`. A card key holds no slash or dot.
fn make_record_path(state_folder: &Path, key: &CardKey) -> PathBuf {
    find_gates_folder(state_folder).join(format!("{}.json", key.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A review of TREE with VERDICT and the counts `p0` 0 and `p1` P1.
    fn make_review(verdict: ReviewVerdict, tree: &str, p1: u32) -> ReviewRecord {
        ReviewRecord {
            session: "demo-12-review-1".to_owned(),
            verdict,
            commit: "c".repeat(40),
            tree_hash: tree.to_owned(),
            p0: 0,
            p1,
            at: Timestamp::UNIX_EPOCH,
        }
    }

    /// The limit decides when the hub stops a fix loop and calls the
    /// user, so a wrong row either loops forever or stalls a card that
    /// still makes progress.
    #[test]
    fn is_at_correction_limit_stops_stuck_loops() {
        use ReviewVerdict::{Approved, ChangesRequested};
        let cases = [
            (
                "two-rounds-change-request",
                2,
                (ChangesRequested, "a", 1),
                None,
                true,
            ),
            (
                "two-rounds-newer-approval",
                2,
                (Approved, "a", 1),
                Some((ChangesRequested, "a", 1)),
                false,
            ),
            (
                "no-progress-same-tree",
                1,
                (ChangesRequested, "a", 1),
                Some((Approved, "a", 1)),
                true,
            ),
            (
                "progress-other-tree",
                1,
                (ChangesRequested, "b", 1),
                Some((Approved, "a", 1)),
                false,
            ),
            (
                "progress-other-p1",
                1,
                (ChangesRequested, "a", 2),
                Some((Approved, "a", 1)),
                false,
            ),
            (
                "two-approvals",
                0,
                (Approved, "a", 1),
                Some((Approved, "a", 1)),
                false,
            ),
        ];
        for (name, rounds, (verdict, tree, p1), previous, expected) in cases {
            let record = GateRecord {
                correction_rounds: rounds,
                review: Some(make_review(verdict, tree, p1)),
                previous_review: previous.map(|(verdict, tree, p1)| make_review(verdict, tree, p1)),
                ..GateRecord::default()
            };

            let at_limit = is_at_correction_limit(&record);

            assert_eq!(at_limit, expected, "{name}");
        }
    }
}
