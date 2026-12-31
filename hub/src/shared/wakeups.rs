//! Names the changes a scan tells a hub session of. The session
//! hears of them without asking. A scan writes a `Wakeup` into the
//! owning run's log as a `wakeup_handed` event, and that run's
//! `hub next` prints it once.

use serde::{Deserialize, Serialize};

use crate::external::git::MergeTreeState;

/// The start of a failed check's ID. A scan keeps such an ID while
/// the pull request still fails, so it must tell this kind from the
/// others.
pub(crate) const CHECK_FAILED_PREFIX: &str = "pr-check-failed:";

/// The start of a needed rebase's ID. A scan keeps such an ID while
/// the card still needs that rebase, so it must tell this kind from
/// the others.
pub(crate) const REBASE_NEEDED_PREFIX: &str = "rebase-needed:";

/// One change a hub session hears of, written with its `kind` in snake
/// case, such as
/// `{"kind":"pr_check_failed","card":"DEMO-12","repo":"demo/app","pr":498}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Wakeup {
    /// The checks of pull request `pr` in `repo`, such as `demo/app`,
    /// turned to fails. `card` is the card that links it.
    PrCheckFailed { card: String, repo: String, pr: u64 },
    /// An approval request that is no longer open and will not run again.
    /// `ref_id` is its short reference, such as `A0016cd`, and `state`
    /// is `SavedRequest::state`, such as `ran`, `declined` or `expired`.
    RequestFinished {
        ref_id: String,
        state: String,
        summary: String,
    },
    /// A worker slot came free, or a card became ready while one was
    /// free. `active` of `limit` slots are taken, and `ready_todo`
    /// todo cards can start.
    CapacityAvailable {
        active: u32,
        limit: u32,
        ready_todo: usize,
    },
    /// The branch of `card` fell behind its base, or conflicts with it
    /// in text a rebase can settle. `base_commit` is the full ID of
    /// the base's commit, and each new one is one more wakeup.
    RebaseNeeded {
        card: String,
        state: MergeTreeState,
        base_commit: String,
    },
}

impl Wakeup {
    /// Returns the ID that two wakeups for the same change share, such
    /// as `pr-check-failed:demo/app#498`, `request-finished:A0016cd`,
    /// `capacity-available` or `rebase-needed:DEMO-12:<base commit>`.
    pub(crate) fn make_id(&self) -> String {
        match self {
            Wakeup::PrCheckFailed { repo, pr, .. } => format!("{CHECK_FAILED_PREFIX}{repo}#{pr}"),
            Wakeup::RequestFinished { ref_id, .. } => format!("request-finished:{ref_id}"),
            Wakeup::CapacityAvailable { .. } => "capacity-available".to_owned(),
            Wakeup::RebaseNeeded {
                card, base_commit, ..
            } => format!("{REBASE_NEEDED_PREFIX}{card}:{base_commit}"),
        }
    }
}
