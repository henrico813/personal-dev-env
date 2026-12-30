//! Tests of the work in `src/shared/run_folder_search.rs`.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use hub::shared::HubError;
use hub::shared::run_folder_search::find_run_folder;

use crate::common::TempFolder;

/// A worker's `hub report` that writes to the wrong run folder never
/// reaches its hub. So `--run` wins over `HUB_RUN`, and both win over
/// the folder of the hub running on this machine.
#[test]
fn find_run_folder_prefers_flag_then_env() {
    let folder = TempFolder::new();
    let flag_run = folder.path().join("flag-run");
    let env_run = folder.path().join("env-run");
    fs::create_dir(&flag_run).unwrap();
    fs::create_dir(&env_run).unwrap();
    let local_state = folder.path().join("state");
    fs::create_dir(&local_state).unwrap();
    let _live = hold_watcher_lock(&local_state.join("herdr-hub.live"));
    let cases = [
        (
            "flag-and-env",
            Some(flag_run.as_path()),
            Some(env_run.as_os_str()),
            &flag_run,
        ),
        ("env-only", None, Some(env_run.as_os_str()), &env_run),
    ];

    for (case_name, given, hub_run, expected) in cases {
        let found = find_run_folder(given, hub_run, Some(&local_state))
            .unwrap_or_else(|error| panic!("{case_name}: {error}"));

        assert_eq!(
            found.path(),
            std::path::absolute(expected).unwrap(),
            "{case_name}"
        );
    }
}

/// A mistyped `--run` is wrong usage, so the command stops with exit 2
/// rather than use the folder of the hub running on this machine.
#[test]
fn find_run_folder_rejects_missing_folder() {
    let folder = TempFolder::new();
    let missing = folder.path().join("missing");
    let local_state = folder.path().join("state");
    fs::create_dir(&local_state).unwrap();
    let _live = hold_watcher_lock(&local_state.join("herdr-hub.live"));

    let found = find_run_folder(Some(&missing), None, Some(&local_state));

    assert!(
        matches!(found, Err(HubError::Usage(_))),
        "{:?}",
        found.map(|run| run.path().to_owned())
    );
}

/// `hub status` with no `--run`, in a pane with no `HUB_RUN`, falls
/// back to the search. It must take the folder whose `hub next` holds
/// the lock, even when another run wrote events later. Between
/// `hub next` runs no lock is held, and the command must still read the
/// hub that worked last, not an older finished run or an error. The
/// two no-lock cases swap the ages, so the order the folders are listed
/// in cannot decide the answer.
#[test]
fn find_run_folder_picks_running_else_newest() {
    const HOUR: u64 = 60 * 60;
    struct Case {
        name: &'static str,
        running: Option<&'static str>,
        a_age_secs: u64,
        b_age_secs: u64,
        expected: &'static str,
    }
    let cases = [
        Case {
            name: "one-running",
            running: Some("herdr-hub.live"),
            a_age_secs: HOUR,
            b_age_secs: 2 * HOUR,
            expected: "herdr-hub.live",
        },
        Case {
            name: "a-newest",
            running: None,
            a_age_secs: HOUR,
            b_age_secs: 2 * HOUR,
            expected: "herdr-hub.a",
        },
        Case {
            name: "b-newest",
            running: None,
            a_age_secs: 2 * HOUR,
            b_age_secs: HOUR,
            expected: "herdr-hub.b",
        },
    ];

    for case in cases {
        let local_state = TempFolder::new();
        make_finished_run(&local_state.path().join("herdr-hub.a"), case.a_age_secs);
        make_finished_run(&local_state.path().join("herdr-hub.b"), case.b_age_secs);
        let _lock = case
            .running
            .map(|name| hold_watcher_lock(&local_state.path().join(name)));

        let found = find_run_folder(None, None, Some(local_state.path()))
            .unwrap_or_else(|error| panic!("{}: {error}", case.name));

        assert_eq!(
            found.path(),
            local_state.path().join(case.expected),
            "{}",
            case.name
        );
    }
}

/// During an auto run the user's hub and the auto hub both run. The
/// user's `hub status` must read their own hub, not stop with an error
/// or read the auto run. Only the auto run's folder has `approved.md`.
#[test]
fn find_run_folder_skips_running_auto_run() {
    let local_state = TempFolder::new();
    let _auto = hold_watcher_lock(&local_state.path().join("herdr-hub.auto"));
    fs::write(local_state.path().join("herdr-hub.auto/approved.md"), "").unwrap();
    let _front = hold_watcher_lock(&local_state.path().join("herdr-hub.front"));

    let found = find_run_folder(None, None, Some(local_state.path())).unwrap();

    assert_eq!(found.path(), local_state.path().join("herdr-hub.front"));
}

/// While the user's hub handles a line, its `hub next` is not running,
/// so during two auto runs only the auto runs hold a lock. The user's
/// `hub status` must still read their own hub, the folder without an
/// `approved.md` written to last, not stop with an error. A finished
/// auto run written to later must not win.
#[test]
fn find_run_folder_own_hub_beats_autos() {
    let local_state = TempFolder::new();
    let _auto_locks: Vec<fs::File> = ["herdr-hub.auto1", "herdr-hub.auto2"]
        .iter()
        .map(|name| {
            let run = local_state.path().join(name);
            let lock = hold_watcher_lock(&run);
            fs::write(run.join("approved.md"), "").unwrap();
            lock
        })
        .collect();
    let finished_auto = local_state.path().join("herdr-hub.done");
    make_finished_run(&finished_auto, 30);
    fs::write(finished_auto.join("approved.md"), "").unwrap();
    make_finished_run(&local_state.path().join("herdr-hub.own"), 60);
    make_finished_run(&local_state.path().join("herdr-hub.old"), 60 * 60);

    let found = find_run_folder(None, None, Some(local_state.path())).unwrap();

    assert_eq!(found.path(), local_state.path().join("herdr-hub.own"));
}

/// Two running hubs that are not auto runs give no way to tell which
/// one the user means, and picking one could show the wrong run. So
/// the search names both folders and asks for `--run`, rather than
/// taking the folder used last.
#[test]
fn find_run_folder_rejects_two_running_own_hubs() {
    let local_state = TempFolder::new();
    make_finished_run(&local_state.path().join("herdr-hub.last"), 60 * 60);
    let _first = hold_watcher_lock(&local_state.path().join("herdr-hub.first"));
    let _second = hold_watcher_lock(&local_state.path().join("herdr-hub.second"));

    let found = find_run_folder(None, None, Some(local_state.path()));

    match found {
        Err(HubError::Usage(message)) => {
            assert!(message.contains("herdr-hub.first"), "{message}");
            assert!(message.contains("herdr-hub.second"), "{message}");
        }
        found => panic!("{:?}", found.map(|run| run.path().to_owned())),
    }
}

/// Makes the run folder `path` and locks its `.watcher.lock` as a
/// running `hub next` does, until the returned file closes.
fn hold_watcher_lock(path: &Path) -> fs::File {
    fs::create_dir(path).unwrap();
    let lock = fs::File::create(path.join(".watcher.lock")).unwrap();
    lock.lock().unwrap();
    lock
}

/// Makes a finished run folder at `path`, with a lock file nothing
/// holds and an `events.jsonl` last changed `age_secs` ago.
fn make_finished_run(path: &Path, age_secs: u64) {
    fs::create_dir(path).unwrap();
    fs::File::create(path.join(".watcher.lock")).unwrap();
    fs::File::create(path.join("events.jsonl"))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(age_secs))
        .unwrap();
}
