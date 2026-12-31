//! Tests of the watch's share check, which clears a network share that
//! hangs. Each test passes made-up times to `check_share`, so no test
//! waits a minute. A stand-in probe that sleeps acts as a read on a
//! hung share.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use hub::watch::share::{ShareMemory, SharePaths, check_share};

use crate::common::{TempFolder, read_script_calls};

/// Writes the script NAME with BODY in the test's folder, ready to run.
fn write_script_body(folder: &TempFolder, name: &str, body: &str) -> PathBuf {
    let script = folder.path().join(name);
    fs::write(&script, body).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

/// A probe that gives no answer while a test runs, as a read on a hung
/// share does.
fn write_hung_probe(folder: &TempFolder) -> PathBuf {
    write_script_body(folder, "probe", "#!/bin/sh\nexec sleep 30\n")
}

/// Share paths in the test's folder, with a share file that runs
/// `probe` and `clear`.
fn write_share_file(folder: &TempFolder, probe: &Path, clear: &Path) -> SharePaths {
    let paths = SharePaths {
        share_file: folder.path().join("hub-share.toml"),
        clear_log: folder.path().join("share-clear.log"),
    };
    let text = format!(
        "probe = [{:?}]\nclear = [{:?}]\n",
        probe.display().to_string(),
        clear.display().to_string()
    );
    fs::write(&paths.share_file, text).unwrap();
    paths
}

/// Runs one check at each of these seconds after `start`.
fn check_at(
    paths: &SharePaths,
    notifier: &Path,
    memory: &mut ShareMemory,
    start: SystemTime,
    seconds: &[u64],
) {
    for second in seconds {
        check_share(
            paths,
            notifier,
            memory,
            start + Duration::from_secs(*second),
        );
    }
}

/// A probe that waits for the file `cleared`, which the stand-in clear
/// makes, then exits with `exit_code`, as ending this PC's session
/// frees a read stuck on the share. The probe gives up after 30
/// seconds. Returns the probe and the clear.
fn write_probe_freed_by_clear(folder: &TempFolder, exit_code: i32) -> (PathBuf, PathBuf) {
    let cleared = folder.path().join("cleared");
    let probe_body = format!(
        "#!/bin/sh\nfor _ in $(seq 600); do\n  [ -e '{flag}' ] && exit {exit_code}\n  sleep 0.05\ndone\nexit 1\n",
        flag = cleared.display()
    );
    let probe = write_script_body(folder, "probe", &probe_body);
    let clear_body = format!("#!/bin/sh\ntouch '{}'\n", cleared.display());
    let clear = write_script_body(folder, "clear", &clear_body);
    (probe, clear)
}

/// Checks at `now` until a check shows that the probe ended, by a log
/// line or a notice, for at most 5 seconds. A probe that ends is seen
/// only at the first check after it ends.
fn check_until_probe_ends(
    paths: &SharePaths,
    notifier: &Path,
    memory: &mut ShareMemory,
    now: SystemTime,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let has_lines = !check_share(paths, notifier, memory, now).is_empty();
        let was_notified = !read_script_calls(notifier).is_empty();
        let is_late = Instant::now() >= deadline;
        if has_lines || was_notified || is_late {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Returns the title and message of each notice the stand-in
/// `moshi-hook` got, from its arguments
/// `notify --strict --source hub --title TITLE MESSAGE`.
fn read_notices(notifier: &Path) -> Vec<(String, String)> {
    read_script_calls(notifier)
        .into_iter()
        .map(|call| (call[5].clone(), call[6].clone()))
        .collect()
}

/// Returns the title of each notice the stand-in `moshi-hook` got.
fn read_notice_titles(notifier: &Path) -> Vec<String> {
    read_notices(notifier)
        .into_iter()
        .map(|(title, _)| title)
        .collect()
}

/// One slow read must not end this PC's session on the server, so the
/// clear waits for a second miss in a row.
#[test]
fn check_share_clears_after_two_missed_probes() {
    let folder = TempFolder::new();
    let clear = folder.write_script("clear", "", "", 0);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_share_file(&folder, &write_hung_probe(&folder), &clear);
    let mut memory = ShareMemory::default();
    let start = SystemTime::now();

    // The watch checks each second, so the miss at second 30 is seen
    // again at each later check.
    check_at(&paths, &notifier, &mut memory, start, &[0, 30, 31, 59]);
    let clears_after_one_miss = read_script_calls(&clear).len();
    check_at(&paths, &notifier, &mut memory, start, &[60]);

    assert_eq!(clears_after_one_miss, 0);
    assert_eq!(read_script_calls(&clear).len(), 1);
}

/// A clear that did not help must not run at every miss, even after
/// systemd restarts a watch that crashed. The next clear comes 10
/// minutes after the last one.
#[test]
fn check_share_waits_ten_minutes_across_restart() {
    let folder = TempFolder::new();
    let clear = folder.write_script("clear", "", "", 0);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_share_file(&folder, &write_hung_probe(&folder), &clear);
    let start = SystemTime::now();

    // The first clear runs at second 60.
    check_at(
        &paths,
        &notifier,
        &mut ShareMemory::default(),
        start,
        &[0, 30, 60],
    );
    // A restarted watch starts with no memory and a probe of its own.
    let mut restarted = ShareMemory::default();
    let rest_of_wait = [120, 150, 180, 240, 300, 360, 420, 480, 540, 600];
    check_at(&paths, &notifier, &mut restarted, start, &rest_of_wait);
    let clears_in_wait = read_script_calls(&clear).len();
    check_at(&paths, &notifier, &mut restarted, start, &[660]);

    assert_eq!(clears_in_wait, 1);
    assert_eq!(read_script_calls(&clear).len(), 2);
}

/// A share the clear cannot fix must not get a clear every 10 minutes
/// for good. After 3 clears in one hang the watch stops and tells the
/// user once, after a notice for each clear that did not help.
#[test]
fn check_share_stops_clearing_after_three_clears() {
    let folder = TempFolder::new();
    let clear = folder.write_script("clear", "", "", 0);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_share_file(&folder, &write_hung_probe(&folder), &clear);
    let mut memory = ShareMemory::default();
    let start = SystemTime::now();

    // Clears at minutes 1, 11 and 21. The fourth would come at 31.
    let every_minute: Vec<u64> = (1..=41).map(|minute| minute * 60).collect();
    check_at(&paths, &notifier, &mut memory, start, &[0, 30]);
    check_at(&paths, &notifier, &mut memory, start, &every_minute);

    assert_eq!(read_script_calls(&clear).len(), 3);
    assert_eq!(
        read_notice_titles(&notifier),
        [
            "Hung share not cleared",
            "Hung share not cleared",
            "Hung share not cleared",
            "Share clearing stopped",
        ]
    );
}

/// The user learns from the phone that the clear worked, so no step is
/// left for them.
#[test]
fn check_share_tells_phone_share_answers_again() {
    let folder = TempFolder::new();
    let (probe, clear) = write_probe_freed_by_clear(&folder, 0);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_share_file(&folder, &probe, &clear);
    let mut memory = ShareMemory::default();
    let start = SystemTime::now();

    check_at(&paths, &notifier, &mut memory, start, &[0, 30, 60]);
    check_until_probe_ends(
        &paths,
        &notifier,
        &mut memory,
        start + Duration::from_secs(61),
    );

    assert_eq!(read_notice_titles(&notifier), ["Share answers again"]);
}

/// A soft mount can end a stuck read with an error while the server is
/// still down. Such a probe must not tell the user the share works.
#[test]
fn check_share_keeps_hang_when_probe_fails() {
    let folder = TempFolder::new();
    let (probe, clear) = write_probe_freed_by_clear(&folder, 1);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_share_file(&folder, &probe, &clear);
    let mut memory = ShareMemory::default();
    let start = SystemTime::now();

    check_at(&paths, &notifier, &mut memory, start, &[0, 30, 60]);
    check_until_probe_ends(
        &paths,
        &notifier,
        &mut memory,
        start + Duration::from_secs(61),
    );

    assert_eq!(read_notice_titles(&notifier), Vec::<String>::new());
}

/// A failed clear sends the phone the command's error, such as the
/// sudo rule a NAS update removed, so the user knows what to fix.
#[test]
fn check_share_sends_clear_error_to_phone() {
    let folder = TempFolder::new();
    let clear = folder.write_script("clear", "", "sudo: a password is required\n", 1);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_share_file(&folder, &write_hung_probe(&folder), &clear);
    let mut memory = ShareMemory::default();

    check_at(
        &paths,
        &notifier,
        &mut memory,
        SystemTime::now(),
        &[0, 30, 60],
    );

    let notices = read_notices(&notifier);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].0, "Hung share not cleared");
    assert!(
        notices[0].1.contains("sudo: a password is required"),
        "{notices:?}"
    );
}
