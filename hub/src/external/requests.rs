//! Reads the approval request files, read-only. The programs in this
//! repository's `pdev/` folder, such as pde-gh-write, save every tool's
//! requests in one folder and run the approved ones. Only the user
//! approves a request.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

/// The folder of request files, `pde/approval/` in the state folder
/// `XDG_STATE_HOME` names, else in `~/.local/state`.
pub struct RequestFolder {
    folder: PathBuf,
}

/// The states of a request pdev's runner has not finished. An
/// `approved` request waits for its run to start.
const OPEN_STATES: [&str; 3] = ["pending", "approved", "running"];

/// pdev's `approval.RecordVersion`, the one request file version whose
/// state this hub trusts.
const RECORD_VERSION: u64 = 1;

/// The state shown for a file whose version is a whole number larger
/// than `RECORD_VERSION`, which only a newer pdev writes.
const NEEDS_NEWER_HUB: &str = "needs a newer hub";

/// The state shown for a file with no version, or one no pdev reads,
/// such as zero or a string.
const UNKNOWN_VERSION: &str = "unknown version";

/// How long a request keeps its session after its last change, in any
/// state. A worker often files its next request soon after one runs.
const RECENT_REQUEST_AGE: SignedDuration = SignedDuration::from_secs(60 * 60);

/// pdev's `approval.Expiry`. Its runner gives up on a pending or
/// approved request this long after the last change, so the request
/// never runs.
const REQUEST_EXPIRY: SignedDuration = SignedDuration::from_secs(4 * 60 * 60);

/// The pane and session that filed one request of any tool. The
/// request waits on the user or on its run, or ran lately. Each field
/// is `None` when the request came from outside Herdr or OpenCode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestSource {
    pub pane_id: Option<String>,
    pub session_id: Option<String>,
}

/// The open requests, the ones a newer pdev may still act on, the
/// others changed in the last hour, and how many files did not parse.
#[derive(Debug, Default)]
pub struct OpenRequests {
    pub requests: Vec<RequestSource>,
    /// Requests whose `may_be_open` is true. The hub cannot tell
    /// whether one waits.
    pub newer: Vec<RequestSource>,
    /// Requests that changed in the last hour and are in neither list
    /// above, such as ones that ran, were declined or have an unknown
    /// version.
    pub recent: Vec<RequestSource>,
    pub bad_files: usize,
}

/// One request file in `pde/approval/`, of any tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedRequest {
    pub id: String,
    /// The saved `state`, or `expired` for a pending or approved
    /// request past `REQUEST_EXPIRY`. A file of a larger version than
    /// `RECORD_VERSION` gives `needs a newer hub` at any age, and a
    /// file of no version or any other gives `unknown version`.
    pub state: String,
    /// pdev's runner may still act on it. Its file has version
    /// `RECORD_VERSION`, and its state is pending, approved or running,
    /// and changed within `REQUEST_EXPIRY`. A run that died stays
    /// `running` in its file, and nothing retries it.
    pub is_open: bool,
    /// A newer pdev may still answer or run it, and this hub cannot
    /// tell. Its file has a version larger than `RECORD_VERSION` and
    /// changed within `REQUEST_EXPIRY`, whatever its state.
    pub may_be_open: bool,
    /// The last change, from `updated`, else `created`, else the file
    /// time. `None` when none can be read.
    pub changed: Option<Timestamp>,
    /// What the request changes, from the `card` object in its file,
    /// such as `merge #15, demo/app`. A request with no card shows `-`.
    pub summary: String,
    pub source: RequestSource,
}

impl SavedRequest {
    /// Returns the short reference the design gives an approval, `A`
    /// and the ID's first six characters, such as `A0016cd`.
    pub fn reference(&self) -> String {
        format!("A{}", self.id.chars().take(6).collect::<String>())
    }

    /// Returns how long a pending request has before it expires, or
    /// `None` when it is not pending or has no time.
    pub fn find_time_left(&self, now: Timestamp) -> Option<SignedDuration> {
        let changed = self.changed.filter(|_| self.state == "pending")?;
        Some(REQUEST_EXPIRY - now.duration_since(changed))
    }
}

/// Every request file, and how many did not parse.
#[derive(Debug, Default)]
pub struct SavedRequests {
    pub requests: Vec<SavedRequest>,
    pub bad_files: usize,
}

impl RequestFolder {
    pub fn new(folder: PathBuf) -> RequestFolder {
        RequestFolder { folder }
    }

    /// The folder, for the error when it cannot be read.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Returns requests still pending, approved or running, those a
    /// newer pdev may still act on, and the others changed in the last
    /// hour by the system clock. A missing folder is no requests.
    pub fn list_open_requests(&self) -> io::Result<OpenRequests> {
        let now = Timestamp::now();
        let saved = self.list_saved_requests(now)?;
        let mut open = OpenRequests {
            bad_files: saved.bad_files,
            ..OpenRequests::default()
        };
        for request in saved.requests {
            if request.is_open {
                open.requests.push(request.source);
            } else if request.may_be_open {
                open.newer.push(request.source);
            } else if is_changed_recently(request.changed, now) {
                open.recent.push(request.source);
            }
        }
        Ok(open)
    }

    /// Tells whether pdev still keeps the request `id` at `now`, so a
    /// rerun of the command that filed it reads its saved state. pdev
    /// replaces a request of any state once its last change is older
    /// than `REQUEST_EXPIRY`. A missing file is not kept. A file this
    /// hub cannot read or date counts as kept, since pdev may still
    /// answer it.
    pub fn is_request_kept(&self, id: &str, now: Timestamp) -> bool {
        // An ID of any other form names no request file.
        let is_empty = id.is_empty();
        let has_only_hex_digits = id.chars().all(|digit| digit.is_ascii_hexdigit());
        if is_empty || !has_only_hex_digits {
            return false;
        }
        let path = self.folder.join(format!("{id}.json"));
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => return error.kind() != io::ErrorKind::NotFound,
        };
        let changed = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|raw| read_changed_time(&raw, &path));
        changed.is_none_or(|changed| now.duration_since(changed) <= REQUEST_EXPIRY)
    }

    /// Reads every request file, judging expiry at `now`. A missing
    /// folder is no requests.
    pub fn list_saved_requests(&self, now: Timestamp) -> io::Result<SavedRequests> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(SavedRequests::default());
            }
            Err(error) => return Err(error),
        };
        let mut saved = SavedRequests::default();
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let request = fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .and_then(|raw| parse_request(&raw, &path, now));
            match request {
                Some(request) => saved.requests.push(request),
                None => saved.bad_files += 1,
            }
        }
        Ok(saved)
    }
}

/// How a request file's `version` compares with `RECORD_VERSION`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VersionKind {
    Known,
    /// A whole number larger than `RECORD_VERSION`.
    Newer,
    /// Missing, lower, or not a whole number, which no pdev reads.
    Unknown,
}

/// Returns how the file's `version` compares with `RECORD_VERSION`.
fn read_version_kind(raw: &Value) -> VersionKind {
    match raw["version"].as_u64() {
        Some(RECORD_VERSION) => VersionKind::Known,
        Some(version) if version > RECORD_VERSION => VersionKind::Newer,
        _ => VersionKind::Unknown,
    }
}

/// Returns one request file's request, or `None` when it has no
/// `state`. A file of a larger version needs none, since a newer pdev
/// may save the state in another form.
fn parse_request(raw: &Value, path: &Path, now: Timestamp) -> Option<SavedRequest> {
    let version = read_version_kind(raw);
    let saved_state = match (raw["state"].as_str(), version) {
        (Some(saved_state), _) => saved_state,
        (None, VersionKind::Newer) => "",
        (None, _) => return None,
    };
    let read_text = |field: &str| raw[field].as_str().map(str::to_owned);
    let changed = read_changed_time(raw, path);
    let is_old = changed.is_some_and(|changed| now.duration_since(changed) > REQUEST_EXPIRY);
    let is_expired = is_old && matches!(saved_state, "pending" | "approved");
    // A newer pdev may give a state another meaning, so the hub shows
    // no saved state of a version it does not know.
    let state = match version {
        VersionKind::Newer => NEEDS_NEWER_HUB,
        VersionKind::Unknown => UNKNOWN_VERSION,
        VersionKind::Known if is_expired => "expired",
        VersionKind::Known => saved_state,
    };
    let has_known_version = version == VersionKind::Known;
    let has_newer_version = version == VersionKind::Newer;
    let has_open_state = OPEN_STATES.contains(&saved_state);
    let id = read_text("id").unwrap_or_else(|| {
        let stem = path.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    });
    Some(SavedRequest {
        id,
        state: state.to_owned(),
        is_open: has_known_version && has_open_state && !is_old,
        may_be_open: has_newer_version && !is_old,
        changed,
        summary: describe_approval_card(&raw["card"]),
        source: RequestSource {
            pane_id: read_text("pane_id"),
            session_id: read_text("session_id"),
        },
    })
}

/// Returns the request's last change. Each save that changes a
/// request sets `updated`, so a request the user approved long after
/// it was filed counts from when it ran.
fn read_changed_time(raw: &Value, path: &Path) -> Option<Timestamp> {
    let saved = raw["updated"]
        .as_str()
        .or_else(|| raw["created"].as_str())
        .and_then(|text| text.parse::<Timestamp>().ok());
    saved.or_else(|| {
        let modified = fs::metadata(path).and_then(|data| data.modified()).ok()?;
        Timestamp::try_from(modified).ok()
    })
}

/// Returns a summary of a request file's `card` object, such as
/// `Tracker: create issue, PROJ project`. The card holds what the
/// approval popup shows, for every tool. A card with no tool label
/// starts at the action, and a card with a label and no action gives
/// the label alone, as in `Tracker, PROJ project`. A missing or empty
/// card gives `-`.
fn describe_approval_card(card: &Value) -> String {
    let read_text = |field: &str| card[field].as_str().unwrap_or_default();
    let action = format!("{} {}", read_text("action"), read_text("target"));
    let what = match (read_text("tool"), action.trim()) {
        ("", action) => action.to_owned(),
        (tool, "") => tool.to_owned(),
        (tool, action) => format!("{tool}: {action}"),
    };
    let summary = match read_text("where") {
        "" => what,
        place if what.is_empty() => place.to_owned(),
        place => format!("{what}, {place}"),
    };
    if summary.is_empty() {
        "-".to_owned()
    } else {
        summary
    }
}

/// Tells whether a request changed in the last hour. A request with no
/// readable time, or one changed after `now`, counts as recent, so it
/// keeps its session.
fn is_changed_recently(changed: Option<Timestamp>, now: Timestamp) -> bool {
    changed.is_none_or(|changed| now.duration_since(changed) < RECENT_REQUEST_AGE)
}
