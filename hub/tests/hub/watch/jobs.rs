//! Tests of the work in `src/watch/jobs.rs`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use hub::watch::jobs::{JobFacts, JobPaths, JobsMemory, prune_old_runs, start_due_jobs};
use jiff::SignedDuration;
use jiff::civil::time;

use crate::common::{TempFolder, make_time};
use crate::watch::{NOW, format_run_line, read_alert_titles, write_job_file};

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

/// What the watch knows at 03:00 while a worker works and the user is
/// here, so an `idle_for` or `when_away` job waits.
fn make_job_facts() -> JobFacts {
    JobFacts {
        local_time: time(3, 0, 0, 0),
        no_work_for: None,
        user_away: false,
    }
}

/// What the watch knows at 14:30 when no worker has worked for two
/// hours and the user is away.
fn make_idle_afternoon_facts() -> JobFacts {
    JobFacts {
        local_time: time(14, 30, 0, 0),
        no_work_for: Some(SignedDuration::from_hours(2)),
        user_away: true,
    }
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
    let failures = start_due_jobs(&paths, &hub, &notifier, now, &make_job_facts(), &mut memory);
    for runner in &mut memory.runners {
        runner.wait().unwrap();
    }

    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(read_started_jobs(&folder), ["due-early", "never-ran"]);
}

/// chezmoi installs this job file on every machine, so a mistake in it
/// would stop its jobs everywhere at once.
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
    let failures = start_due_jobs(&paths, &hub, &notifier, now, &make_job_facts(), &mut memory);
    for runner in &mut memory.runners {
        runner.wait().unwrap();
    }

    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(read_started_jobs(&folder), ["clean", "prs"]);
}

/// The shipped `groom` job starts a model session, so it must wait
/// until no session but a hub has worked for an hour, or it runs while
/// the user works.
#[test]
fn start_due_jobs_holds_groom_until_idle() {
    let folder = TempFolder::new();
    let hub = write_runner_stand_in(&folder);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = JobPaths {
        job_file: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../chezmoi/dot_config/pde/hub-jobs.toml"),
        folder: folder.path().join("jobs"),
    };
    // The other jobs ran a minute ago, so only groom is due and the
    // cap of two starts per check cannot be what holds it back.
    fs::create_dir_all(&paths.folder).unwrap();
    let runs = [
        format_run_line("prs", "2026-12-13T14:29:00Z"),
        format_run_line("clean", "2026-12-13T14:29:00Z"),
    ];
    fs::write(paths.folder.join("runs.jsonl"), runs.concat()).unwrap();
    let mut memory = JobsMemory::default();
    let now = make_time(NOW).timestamp();

    start_due_jobs(&paths, &hub, &notifier, now, &make_job_facts(), &mut memory);
    for runner in &mut memory.runners {
        runner.wait().unwrap();
    }
    let started_while_busy = read_started_jobs(&folder);
    // The user is here, so only `idle_for` can let groom start.
    let idle_user_here = JobFacts {
        user_away: false,
        ..make_idle_afternoon_facts()
    };
    start_due_jobs(&paths, &hub, &notifier, now, &idle_user_here, &mut memory);
    for runner in &mut memory.runners {
        runner.wait().unwrap();
    }

    assert!(started_while_busy.is_empty(), "{started_while_busy:?}");
    assert_eq!(read_started_jobs(&folder), ["groom"]);
}

/// A job set to wait for an idle PC, for the end of its quiet hours or
/// for the user to leave must not start before that, or a heavy job
/// runs while the user works.
#[test]
fn start_due_jobs_skips_job_outside_guards() {
    let folder = TempFolder::new();
    let hub = write_runner_stand_in(&folder);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let user_here = JobFacts {
        user_away: false,
        ..make_idle_afternoon_facts()
    };
    let worker_working = JobFacts {
        no_work_for: None,
        ..make_idle_afternoon_facts()
    };
    let cases = [
        (
            "idle-too-short",
            r#"idle_for = "3h""#,
            make_idle_afternoon_facts(),
        ),
        ("worker-working", r#"idle_for = "1h""#, worker_working),
        (
            "in-quiet-hours",
            r#"quiet_hours = "14:00-15:00""#,
            make_idle_afternoon_facts(),
        ),
        ("user-here", "when_away = true", user_here),
    ];

    for (case_name, guard, facts) in cases {
        let table = "[[job]]\nname = \"groom\"\nevery = \"1h\"\nrun = [\"true\"]";
        let paths = write_job_file(&folder, &format!("{table}\n{guard}\n"));
        let mut memory = JobsMemory::default();

        let now = make_time(NOW).timestamp();
        let failures = start_due_jobs(&paths, &hub, &notifier, now, &facts, &mut memory);

        assert!(failures.is_empty(), "{case_name}: {failures:?}");
        assert!(memory.runners.is_empty(), "{case_name}");
    }
}

/// A job that names all three guards must still start once each holds,
/// or a guarded job never runs. A held job stays due, so it starts the
/// minute its quiet hours end.
#[test]
fn start_due_jobs_starts_job_meeting_guards() {
    let folder = TempFolder::new();
    let hub = write_runner_stand_in(&folder);
    let notifier = folder.write_script("moshi-hook", "", "", 0);
    let paths = write_job_file(
        &folder,
        r#"
[[job]]
name = "groom"
every = "1h"
run = ["true"]
idle_for = "1h"
quiet_hours = "22:00-07:00"
when_away = true
"#,
    );
    let mut facts = JobFacts {
        local_time: time(6, 59, 0, 0),
        no_work_for: Some(SignedDuration::from_hours(2)),
        user_away: true,
    };
    let mut memory = JobsMemory::default();

    let now = make_time(NOW).timestamp();
    let held_failures = start_due_jobs(&paths, &hub, &notifier, now, &facts, &mut memory);
    let was_held = memory.runners.is_empty();
    facts.local_time = time(7, 0, 0, 0);
    let failures = start_due_jobs(&paths, &hub, &notifier, now, &facts, &mut memory);
    for runner in &mut memory.runners {
        runner.wait().unwrap();
    }

    assert!(held_failures.is_empty(), "{held_failures:?}");
    assert!(was_held, "the job started in its quiet hours");
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(read_started_jobs(&folder), ["groom"]);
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
    let facts = make_job_facts();
    start_due_jobs(&paths, &hub, &notifier, now, &facts, &mut memory);
    let failures = start_due_jobs(&paths, &hub, &notifier, now, &facts, &mut memory);
    let titles_while_broken = read_alert_titles(&notifier);
    fs::write(&paths.job_file, "").unwrap();
    start_due_jobs(&paths, &hub, &notifier, now, &facts, &mut memory);
    fs::write(&paths.job_file, broken).unwrap();
    start_due_jobs(&paths, &hub, &notifier, now, &facts, &mut memory);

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
