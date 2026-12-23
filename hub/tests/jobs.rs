mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use hub::watch::jobs::{JobPaths, JobsMemory, RunBy, prune_old_runs, run_job, start_due_jobs};
use jiff::Timestamp;
use serde_json::{Value, json};
use signal_hook::consts::SIGTERM;

use common::{TempFolder, make_time, read_script_calls};

/// The time each test runs its jobs at.
const NOW: &str = "2026-12-13T14:30:00+00:00[UTC]";

/// Job paths in the test's folder, with the job file holding `jobs`.
fn write_job_file(folder: &TempFolder, jobs: &str) -> JobPaths {
    let paths = JobPaths {
        job_file: folder.path().join("hub-jobs.toml"),
        folder: folder.path().join("jobs"),
    };
    fs::write(&paths.job_file, jobs).unwrap();
    paths
}

/// A `runs.jsonl` line for an `ok` run of `job` by the watch that
/// started at `started`.
fn format_run_line(job: &str, started: &str) -> String {
    format!(
        r#"{{"job":"{job}","by":"watch","started":"{started}","ended":"{started}","result":"ok","log":"logs/{job}.log"}}"#
    ) + "\n"
}

/// A stand-in `hub` that marks each job it was asked to run with a file
/// `started-NAME`. A file per job keeps runners that run at once apart.
fn write_runner_stand_in(folder: &TempFolder) -> PathBuf {
    let hub = folder.path().join("hub");
    let body = format!(
        "#!/bin/sh\ntouch '{}/started-'\"$3\"\n",
        folder.path().display()
    );
    fs::write(&hub, body).unwrap();
    fs::set_permissions(&hub, fs::Permissions::from_mode(0o755)).unwrap();
    hub
}

/// Returns the jobs the stand-in `hub` was asked to run, sorted, since
/// runners started at once may run in any order.
fn read_started_jobs(folder: &TempFolder) -> Vec<String> {
    let mut started: Vec<String> = fs::read_dir(folder.path())
        .unwrap()
        .filter_map(|entry| {
            let file_name = entry.unwrap().file_name().into_string().ok()?;
            file_name.strip_prefix("started-").map(str::to_owned)
        })
        .collect();
    started.sort();
    started
}

/// Returns each line of `runs.jsonl` as JSON.
fn read_runs(paths: &JobPaths) -> Vec<Value> {
    let text = fs::read_to_string(paths.folder.join("runs.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// Returns the `result` of each run in `runs.jsonl`.
fn read_results(paths: &JobPaths) -> Vec<String> {
    read_runs(paths)
        .iter()
        .map(|run| run["result"].as_str().unwrap().to_owned())
        .collect()
}

/// Returns the title of each phone notification the stand-in notifier
/// got. `moshi-hook notify` takes the title after `--title`.
fn read_alert_titles(notifier: &Path) -> Vec<String> {
    read_script_calls(notifier)
        .iter()
        .map(|call| call[5].clone())
        .collect()
}

/// Runs job `demo` at `NOW` by hand, with no signal caught.
fn run_demo(paths: &JobPaths, notifier: &Path) -> Vec<String> {
    let now: Timestamp = make_time(NOW).timestamp();
    let stop = AtomicUsize::new(0);
    run_job(paths, notifier, "demo", RunBy::Hand, now, &stop)
        .unwrap()
        .lines
}

/// The watch starts a job that never ran or whose `every` has passed
/// since its last run, up to 30 seconds early so a 30m job does not
/// slip to 31m, and leaves one that ran lately alone. A wrong choice
/// either runs clean far too often or never again.
#[test]
fn start_due_jobs_starts_only_due_jobs() {
    let folder = TempFolder::new();
    let hub = write_runner_stand_in(&folder);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_job_file(
        &folder,
        r#"
[[job]]
name = "recent"
every = "1h"
run = ["true"]

[[job]]
name = "never-ran"
every = "30m"
run = ["true"]

[[job]]
name = "due-early"
every = "30m"
run = ["true"]
"#,
    );
    fs::create_dir_all(&paths.folder).unwrap();
    let runs = [
        format_run_line("recent", "2026-12-13T12:00:00Z"),
        format_run_line("due-early", "2026-12-13T14:00:15Z"),
        format_run_line("recent", "2026-12-13T14:20:00Z"),
    ];
    fs::write(paths.folder.join("runs.jsonl"), runs.concat()).unwrap();
    let mut memory = JobsMemory::default();

    let now = make_time(NOW).timestamp();
    let failures = start_due_jobs(&paths, &hub, &notifier, now, &mut memory);
    for runner in &mut memory.runners {
        runner.wait().unwrap();
    }

    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(read_started_jobs(&folder), ["due-early", "never-ran"]);
}

/// chezmoi installs this job file on every machine, so a mistake in it
/// would stop the clean job everywhere at once.
#[test]
fn start_due_jobs_reads_shipped_job_file() {
    let folder = TempFolder::new();
    let hub = write_runner_stand_in(&folder);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = JobPaths {
        job_file: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../chezmoi/dot_config/pde/hub-jobs.toml"),
        folder: folder.path().join("jobs"),
    };
    let mut memory = JobsMemory::default();

    let now = make_time(NOW).timestamp();
    let failures = start_due_jobs(&paths, &hub, &notifier, now, &mut memory);
    for runner in &mut memory.runners {
        runner.wait().unwrap();
    }

    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(read_started_jobs(&folder), ["clean"]);
}

/// A broken job file stops every job, so the phone hears of it. It
/// hears once while the file stays the same, not every minute, and
/// again when the file breaks the same way after a fix.
#[test]
fn start_due_jobs_alerts_once_per_break() {
    let folder = TempFolder::new();
    let hub = write_runner_stand_in(&folder);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let broken = "[[job]]\nname = \"demo\"\nevery = \"1d\"\nrun = [\"true\"]\n";
    let paths = write_job_file(&folder, broken);
    let mut memory = JobsMemory::default();

    let now = make_time(NOW).timestamp();
    start_due_jobs(&paths, &hub, &notifier, now, &mut memory);
    let failures = start_due_jobs(&paths, &hub, &notifier, now, &mut memory);
    let titles_while_broken = read_alert_titles(&notifier);
    fs::write(&paths.job_file, "").unwrap();
    start_due_jobs(&paths, &hub, &notifier, now, &mut memory);
    fs::write(&paths.job_file, broken).unwrap();
    start_due_jobs(&paths, &hub, &notifier, now, &mut memory);

    assert!(failures[0].contains("every = \"1d\""), "{failures:?}");
    assert_eq!(titles_while_broken, ["hub job file is broken"]);
    assert_eq!(read_alert_titles(&notifier).len(), 2);
    assert!(memory.runners.is_empty());
}

/// The watch reads the runs log each minute, so runs older than 90 days
/// go when it starts, or the file would grow without end. Every other
/// line stays as it was, even one from a later version, or an install
/// of an older version would lose those runs.
#[test]
fn prune_old_runs_keeps_last_90_days() {
    let folder = TempFolder::new();
    let paths = write_job_file(&folder, "");
    fs::create_dir_all(&paths.folder).unwrap();
    let later_version = concat!(
        r#"{"job":"demo","by":"watch","started":"2026-12-01T14:00:00Z","#,
        r#""ended":"2026-12-01T14:00:00Z","result":"skipped","log":"logs/demo.log","extra":1}"#,
        "\n",
    );
    let runs = [
        format_run_line("demo", "2026-09-13T14:00:00Z"),
        later_version.to_owned(),
        "cut short\n".to_owned(),
        format_run_line("demo", "2026-09-15T14:00:00Z"),
    ];
    fs::write(paths.folder.join("runs.jsonl"), runs.concat()).unwrap();

    prune_old_runs(&paths.folder, make_time(NOW).timestamp()).unwrap();

    let kept = fs::read_to_string(paths.folder.join("runs.jsonl")).unwrap();
    assert_eq!(kept, runs[1..].concat());
}

/// A job that keeps failing sends the phone one notification, and one
/// more when it works again. More would bury the phone every 30
/// minutes; fewer would hide a cleanup that stopped working.
#[test]
fn run_job_alerts_once_per_failure_streak() {
    let folder = TempFolder::new();
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let job = folder.write_script("job", "", "", 1);
    let paths = write_job_file(
        &folder,
        &format!(
            "[[job]]\nname = \"demo\"\nevery = \"30m\"\nrun = [\"{}\"]\n",
            job.display()
        ),
    );

    run_demo(&paths, &notifier);
    // Another job's run must not end demo's streak.
    let runs = paths.folder.join("runs.jsonl");
    let text =
        fs::read_to_string(&runs).unwrap() + &format_run_line("other", "2026-12-13T14:00:00Z");
    fs::write(&runs, text).unwrap();
    run_demo(&paths, &notifier);
    folder.write_script("job", "", "", 0);
    run_demo(&paths, &notifier);

    assert_eq!(read_results(&paths), ["failed", "ok", "failed", "ok"]);
    assert_eq!(
        read_alert_titles(&notifier),
        ["hub job demo failed", "hub job demo works again"]
    );
}

/// A job that hangs must not hold its lock forever, or the job never
/// runs again.
#[test]
fn run_job_stops_job_past_its_timeout() {
    let folder = TempFolder::new();
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_job_file(
        &folder,
        "[[job]]\nname = \"demo\"\nevery = \"30m\"\nrun = [\"sh\", \"-c\", \"sleep 30\"]\ntimeout = \"1s\"\n",
    );
    let started = Instant::now();

    let lines = run_demo(&paths, &notifier);

    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(lines, ["job demo timed out"]);
    assert_eq!(read_results(&paths), ["timed_out"]);
}

/// A runner killed mid-run, as when an install restarts the watch,
/// leaves its running file. The next run records it as interrupted, so
/// the phone hears of it instead of the run vanishing.
#[test]
fn run_job_alerts_on_interrupted_run() {
    let folder = TempFolder::new();
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_job_file(
        &folder,
        "[[job]]\nname = \"demo\"\nevery = \"30m\"\nrun = [\"true\"]\n",
    );
    fs::create_dir_all(paths.folder.join("running")).unwrap();
    fs::write(
        paths.folder.join("running/demo.json"),
        r#"{"started":"2026-12-13T14:00:00Z","by":"watch"}"#,
    )
    .unwrap();

    run_demo(&paths, &notifier);

    assert_eq!(read_results(&paths), ["interrupted", "ok"]);
    assert_eq!(
        read_alert_titles(&notifier),
        ["hub job demo failed", "hub job demo works again"]
    );
}

/// A run's line in `runs.jsonl` keeps the end of the job's output, so
/// a failed run says why without the log, which the next run replaces.
#[test]
fn run_job_keeps_output_tail_in_runs() {
    let folder = TempFolder::new();
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_job_file(
        &folder,
        "[[job]]\nname = \"demo\"\nevery = \"30m\"\nrun = [\"sh\", \"-c\", \"echo first; echo last\"]\n",
    );

    run_demo(&paths, &notifier);

    assert_eq!(read_runs(&paths)[0]["tail"], json!(["first", "last"]));
}

/// Ctrl-C on a runner, or a kill of the runner alone, must stop its job
/// too, or the job runs on with no record of how it ended.
#[test]
fn run_job_forwards_signal_to_job() {
    let folder = TempFolder::new();
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let job_ran = folder.path().join("job-ran");
    let paths = write_job_file(
        &folder,
        &format!(
            "[[job]]\nname = \"demo\"\nevery = \"30m\"\nrun = [\"sh\", \"-c\", \"touch '{}' && sleep 30\"]\n",
            job_ran.display()
        ),
    );
    let stop = AtomicUsize::new(0);
    let started = Instant::now();

    let now = make_time(NOW).timestamp();
    let outcome = thread::scope(|scope| {
        // The runner catches SIGTERM once the job runs.
        scope.spawn(|| {
            while !job_ran.exists() && started.elapsed() < Duration::from_secs(5) {
                thread::sleep(Duration::from_millis(10));
            }
            stop.store(SIGTERM as usize, Ordering::Relaxed);
        });
        run_job(&paths, &notifier, "demo", RunBy::Hand, now, &stop).unwrap()
    });

    // Without the forwarded signal, the job runs until SIGKILL after
    // the 10-second grace.
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(outcome.lines, ["job demo was interrupted"]);
    assert_eq!(read_results(&paths), ["interrupted"]);
}
