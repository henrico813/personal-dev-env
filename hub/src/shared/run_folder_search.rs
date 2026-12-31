//! Finds the run folder a command works on. It also lists the
//! `herdr-hub.*` folders for that search and for `hub watch`. Read
//! `find_run_folder` first, whose tests are in
//! `tests/hub/shared/run_folder_search.rs`.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::HubError;
use super::run_folder::RunFolder;

/// The start of each run folder's name. The herdr-hub and auto-run
/// skills make run folders as `~/.local/state/herdr-hub.XXXXXX`.
pub(crate) const RUN_PREFIX: &str = "herdr-hub.";

/// Returns the run folder from `--run`, else from `HUB_RUN`, else the
/// hub's folder in `local_state`, which is `~/.local/state`. `AutoStep`
/// steps pass `None` as `local_state`, since the user's usual hub runs
/// them and a search would find that hub's own folder. That hub's
/// `HUB_RUN` names the same folder, so those steps need `--run`.
///
/// # Errors
///
/// `HubError::Usage` when the folder does not exist. Without `--run`
/// and `HUB_RUN`, also when `local_state` is `None`, when two or more
/// hubs run and neither skipping auto runs nor the newest folder
/// without one leaves exactly one, or when none runs and no folder has
/// an `events.jsonl`.
/// `HubError::File` when `local_state`, a lock file, an `approved.md`
/// or an `events.jsonl` cannot be read.
pub fn find_run_folder(
    given: Option<&Path>,
    hub_run: Option<&OsStr>,
    local_state: Option<&Path>,
) -> Result<RunFolder, HubError> {
    let named = given
        .map(Path::to_path_buf)
        .or_else(|| hub_run.filter(|value| !value.is_empty()).map(PathBuf::from));
    match (named, local_state) {
        (Some(path), _) => RunFolder::open(&path),
        (None, Some(local_state)) => find_hub_folder(local_state),
        (None, None) => Err(HubError::Usage(
            "no run folder; pass --run DIR or set HUB_RUN".to_owned(),
        )),
    }
}

/// Returns the one `herdr-hub.*` folder in `local_state` whose watcher
/// lock a `run_next` holds now. The hub's skill makes each run
/// folder there with `mktemp`, and old ones stay after their hub ends,
/// so only a held lock tells the running hub apart.
///
/// A hub has no `run_next` running while it handles a line. With no
/// lock held, the search takes the folder whose `events.jsonl` changed
/// last, since `run_next` writes there, and names it on stderr.
///
/// During an auto run the user's hub and the auto hub both run. The
/// search then skips folders with an `approved.md`, which only auto
/// runs have, and names the one left on stderr. When only auto runs
/// hold a lock, the user's hub is handling a line, so the search takes
/// the newest folder without an `approved.md`, as it does with no lock
/// held. When that finds none, or two of the user's hubs run, the
/// search stops with an error that names each running folder. The skip
/// needs two locks held, so while the user's hub handles a line during
/// a single auto run the search takes the auto run.
fn find_hub_folder(local_state: &Path) -> Result<RunFolder, HubError> {
    let mut running = Vec::new();
    // Folders with no `run_next` running, and when `events.jsonl`
    // changed.
    let mut resting = Vec::new();
    for run in list_run_folders(local_state)? {
        if run.is_watcher_running()? {
            running.push(run);
        } else if let Some(modified) = read_events_time(&run)? {
            resting.push((modified, run));
        }
    }
    // Newest first, so the first match is the folder written to last.
    resting.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));

    match running.len() {
        0 => {
            let Some((_, run)) = resting.into_iter().next() else {
                return Err(HubError::Usage(
                    "no run folder; no hub here wrote events yet, so pass --run DIR".to_owned(),
                ));
            };
            eprintln!(
                "hub: no hub next is running, so using {}",
                run.path().display()
            );
            Ok(run)
        }
        1 => Ok(running.remove(0)),
        count => {
            let mut own_hubs = Vec::new();
            let mut auto_runs = Vec::new();
            for run in running {
                if run.is_approved_auto_run()? {
                    auto_runs.push(run);
                } else {
                    own_hubs.push(run);
                }
            }
            if own_hubs.len() == 1 {
                let run = own_hubs.remove(0);
                eprintln!("hub: skipping auto runs, so using {}", run.path().display());
                return Ok(run);
            }
            if own_hubs.is_empty() {
                for (_, run) in resting {
                    if !run.is_approved_auto_run()? {
                        eprintln!(
                            "hub: only auto runs have hub next running, so using {}",
                            run.path().display()
                        );
                        return Ok(run);
                    }
                }
            }
            let mut folders: Vec<String> = own_hubs
                .iter()
                .chain(&auto_runs)
                .map(|run| run.path().display().to_string())
                .collect();
            folders.sort();
            Err(HubError::Usage(format!(
                "no run folder; {count} hubs run here, so pass --run with one of {}",
                folders.join(", ")
            )))
        }
    }
}

/// Returns each `herdr-hub.*` folder in `folder`, in the order the
/// file system lists them. Each caller sorts as it needs, and
/// `find_hub_folder`'s stable sort keeps this order between folders
/// whose `events.jsonl` changed at the same time.
///
/// # Errors
///
/// `HubError::File` when `folder` cannot be read. A missing `folder`
/// gives no runs.
pub(crate) fn list_run_folders(folder: &Path) -> Result<Vec<RunFolder>, HubError> {
    let wrap_file_error = |source| HubError::File {
        path: folder.to_path_buf(),
        source,
    };
    let paths: Vec<PathBuf> = match fs::read_dir(folder) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<_, _>>()
            .map_err(wrap_file_error)?,
        // No state folder means no hub ever ran here.
        Err(source) if source.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(source) => return Err(wrap_file_error(source)),
    };
    let runs = paths
        .iter()
        .filter(|path| is_run_folder_name(path))
        // A file with that name is not a run folder.
        .filter_map(|path| RunFolder::open(path).ok())
        .collect();
    Ok(runs)
}

/// Tells whether the path's last part starts with `herdr-hub.`.
pub(crate) fn is_run_folder_name(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with(RUN_PREFIX))
}

/// Tells whether `path` is a `herdr-hub.*` folder right in `runs_folder`,
/// where hubs make their run folders. It compares the paths as given, so a
/// caller that resolves links resolves both.
pub(crate) fn is_run_folder_in(path: &Path, runs_folder: &Path) -> bool {
    let has_run_name = is_run_folder_name(path);
    let is_in_runs_folder = path.parent() == Some(runs_folder);
    has_run_name && is_in_runs_folder
}

/// Returns `path` with every link resolved when it is a `herdr-hub.*`
/// folder right in `runs_folder`, whose links are resolved too. Returns
/// `None` for a missing folder or one elsewhere, so a `herdr-hub.*` link
/// to a folder elsewhere is refused.
pub(crate) fn resolve_run_folder_in(path: &Path, runs_folder: &Path) -> Option<PathBuf> {
    let runs_folder = fs::canonicalize(runs_folder).unwrap_or_else(|_| runs_folder.to_owned());
    let resolved = fs::canonicalize(path).ok()?;
    is_run_folder_in(&resolved, &runs_folder).then_some(resolved)
}

/// Returns when the run's `events.jsonl` last changed, or `None` when
/// the run has none.
pub(crate) fn read_events_time(run: &RunFolder) -> Result<Option<SystemTime>, HubError> {
    let path = run.path().join("events.jsonl");
    match fs::metadata(&path).and_then(|metadata| metadata.modified()) {
        Ok(modified) => Ok(Some(modified)),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(HubError::File { path, source }),
    }
}
