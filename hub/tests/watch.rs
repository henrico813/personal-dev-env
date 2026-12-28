mod common;

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime};

use hub::commands::away::run_away;
use hub::commands::flag::run_flag;
use hub::commands::handoff::run_adopt;
use hub::external::cards::{CardNote, OpenItem, Stage};
use hub::external::herdr::{Agent, AgentStatus, HerdrError, Workspace};
use hub::external::programs::Programs;
use hub::external::programs::pi::PiProgram;
use hub::shared::run_folder::RunFolder;
use hub::shared::{AgentName, Tools};
use hub::watch::background::start_in_background;
use hub::watch::jobs::JobPaths;
use hub::watch::wait::{WaitRequest, run_wait};
use hub::watch::{
    IdleClock, PhoneBackoff, WatchOptions, WatchStart, check_once, restart_stopped_watch,
    run_watch, run_watch_start,
};
use jiff::{SignedDuration, Zoned};
use serde_json::{Value, json};

use common::{
    InMemoryHerdr, InMemoryProgram, OpenCodeRow, TempFolder, TestTools, make_agent,
    make_opencode_session, make_time, make_time_1830, read_events, read_script_calls,
    write_opencode_db,
};

/// The worker most tests watch, named after its card as hubs name
/// workers.
const WORKER: &str = "demo-kb-007-impl";

/// Makes the run folder `herdr-hub.test` beside the test's other
/// files, a name the watch reads, with nothing in it.
fn make_run_folder(test_tools: &TestTools) -> RunFolder {
    let path = test_tools.path().join("herdr-hub.test");
    fs::create_dir(&path).unwrap();
    RunFolder::open(&path).unwrap()
}

/// Makes the run folder, with the running hub `kanban-hub-1` named in its
/// log, as `hub watch start` names it.
fn make_watched_run(test_tools: &mut TestTools) -> RunFolder {
    let run = make_run_folder(test_tools);
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-1", AgentStatus::Idle));
    let started =
        json!({"at": "2026-11-12T08:00:00Z", "event": "watch_started", "hub": "kanban-hub-1"});
    append_event_line(run.path(), &started);
    run
}

/// Adds one line to the run folder's event log, as a hub command does.
fn append_event_line(run_path: &Path, event: &Value) {
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(run_path.join("events.jsonl"))
        .unwrap();
    writeln!(log, "{event}").unwrap();
}

/// Adds NAME to the run's workers, as `hub launch` does.
fn add_worker(run_path: &Path, name: &str) {
    let added = json!({"at": "2026-11-12T08:00:00Z", "event": "worker_added", "name": name});
    append_event_line(run_path, &added);
}

/// Watch options that read the test's run folders and send phone
/// notifications to the stand-in program `notifier`.
fn make_options(test_tools: &TestTools, notifier: &Path, checks: usize) -> WatchOptions {
    WatchOptions {
        poll: Duration::ZERO,
        checks: Some(checks),
        runs_folder: test_tools.path().to_owned(),
        notifier: notifier.to_owned(),
        program: test_tools.path().join("hub"),
        jobs: JobPaths {
            job_file: test_tools.path().join("hub-jobs.toml"),
            folder: test_tools.state_folder().join("hub/jobs"),
        },
    }
}

/// Runs one check at each of these minutes after `start`, with one
/// watch's clock and phone backoff.
fn check_at(test_tools: &TestTools, start: &Zoned, minutes: &[i64]) {
    let notifier = test_tools.path().join("moshi-hook");
    let options = make_options(test_tools, &notifier, 1);
    let mut clock = IdleClock::default();
    let mut backoff = PhoneBackoff::default();
    for minute in minutes {
        let now = start
            .checked_add(SignedDuration::from_mins(*minute))
            .unwrap();
        let failures = check_once(
            &test_tools.tools(),
            &options,
            &mut clock,
            &mut backoff,
            &now,
        )
        .unwrap();
        assert!(failures.is_empty(), "{failures:?}");
    }
}

/// Returns each text Herdr was asked to type into agent NAME's pane.
fn read_prompts(test_tools: &TestTools, name: &str) -> Vec<String> {
    test_tools
        .herdr
        .prompts
        .borrow()
        .iter()
        .filter(|(agent, _)| agent == name)
        .map(|(_, text)| text.clone())
        .collect()
}

/// Has the worker register a wait, as `hub wait` does.
fn register_wait(
    run: &RunFolder,
    pid: Option<u32>,
    file: Option<PathBuf>,
    minutes: u32,
    now: &Zoned,
) {
    let request = WaitRequest {
        name: WORKER.parse().unwrap(),
        pid,
        file,
        deadline_minutes: minutes,
    };
    run_wait(run, &request, now).unwrap();
}

/// Counts the run's log lines of one event kind.
fn count_events(run_path: &Path, kind: &str) -> usize {
    read_events(run_path)
        .into_iter()
        .filter(|event| event["event"] == kind)
        .count()
}

/// Returns the ID of a process that already ended.
fn find_ended_pid() -> u32 {
    let mut child = Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

/// Sets a file's modification time a minute back.
fn age_file_one_minute(path: &Path) {
    let a_minute_ago = SystemTime::now() - Duration::from_secs(60);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(a_minute_ago)
        .unwrap();
}

/// Holds this machine's watch lock as a running watch does, so nothing
/// starts another.
fn hold_watch_lock(test_tools: &TestTools) -> File {
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    let lock = File::create(folder.join("watch.lock")).unwrap();
    lock.lock().unwrap();
    lock
}

/// Returns the calls a stand-in program started in the background
/// logged, waiting up to five seconds for the first.
fn wait_for_script_calls(script: &Path) -> Vec<Vec<String>> {
    for _ in 0..100 {
        let calls = read_script_calls(script);
        if !calls.is_empty() {
            return calls;
        }
        thread::sleep(Duration::from_millis(50));
    }
    Vec::new()
}

/// A worker that ends its turn with no report and no wait waits on
/// nobody, as one did for six hours overnight. It gets one prod after
/// 10 idle minutes for the report it owes. The prod starts a new Herdr
/// state, and one prod per state once reached a quiet worker 291 times.
/// A new message starts a new owed report, which gets one more prod.
#[test]
fn check_once_prods_once_per_owed_report() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    test_tools
        .herdr
        .agents
        .push(make_agent(WORKER, AgentStatus::Idle));
    let start = Zoned::now();

    check_at(&test_tools, &start, &[0, 9, 11, 12]);
    // The prod made the worker take a turn and go idle in a new state.
    // Each `check_at` call starts a new clock, as a restarted watch does.
    test_tools.herdr.agents.last_mut().unwrap().state_seq = 2;
    check_at(&test_tools, &start, &[13, 24, 35]);
    assert_eq!(read_prompts(&test_tools, WORKER).len(), 1);
    assert_eq!(count_events(run.path(), "prod_unanswered"), 1);
    // A message reaches the worker, so it owes a new report.
    let delivered = start.timestamp() + SignedDuration::from_mins(36);
    let message = json!({"at": delivered.to_string(), "event": "delivered",
        "name": WORKER, "id": format!("{WORKER}.20261112-080000.1"), "via": "send"});
    append_event_line(run.path(), &message);
    // The new owed report gets its own prod after 10 idle minutes.
    check_at(&test_tools, &start, &[37, 48]);

    let prompts = read_prompts(&test_tools, WORKER);
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(
        prompts[0].starts_with("hub watch: you have been idle"),
        "{prompts:?}"
    );
}

/// A worker idle 10 minutes after its one prod still owes the report.
/// The watch logs one `prod_unanswered` line for `hub next` to print,
/// so the hub hears of it once and decides what to do.
#[test]
fn check_once_tells_hub_of_unanswered_prod() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    test_tools
        .herdr
        .agents
        .push(make_agent(WORKER, AgentStatus::Idle));
    let start = Zoned::now();
    check_at(&test_tools, &start, &[0, 11]);
    test_tools.herdr.agents.last_mut().unwrap().state_seq = 2;

    check_at(&test_tools, &start, &[12, 21, 23, 40]);

    assert_eq!(count_events(run.path(), "prod_unanswered"), 1);
    assert_eq!(read_prompts(&test_tools, WORKER).len(), 1);
}

/// A prod that does not start a new Herdr state leaves the worker in
/// the idle state that earned the prod. The hub still hears of it only
/// 10 minutes after the prod, so a worker gets time to answer.
#[test]
fn check_once_waits_ten_minutes_after_prod() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    test_tools
        .herdr
        .agents
        .push(make_agent(WORKER, AgentStatus::Idle));
    let start = Zoned::now();

    check_at(&test_tools, &start, &[0, 11, 12, 20]);
    let early = count_events(run.path(), "prod_unanswered");
    check_at(&test_tools, &start, &[21, 32]);

    assert_eq!(read_prompts(&test_tools, WORKER).len(), 1);
    assert_eq!(early, 0);
    assert_eq!(count_events(run.path(), "prod_unanswered"), 1);
}

/// A worker that hands off to a successor leaves the run's work to it.
/// The successor owes the report, and a prod of the old session would
/// make it spend a turn on work it no longer owns.
#[test]
fn check_once_skips_worker_that_has_successor() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), "docs-fix");
    let successor = json!({"at": "2026-11-12T08:01:00Z", "event": "worker_added",
        "name": "docs-fix-2", "after": "docs-fix"});
    append_event_line(run.path(), &successor);
    for name in ["docs-fix", "docs-fix-2"] {
        test_tools
            .herdr
            .agents
            .push(make_agent(name, AgentStatus::Idle));
    }

    check_at(&test_tools, &Zoned::now(), &[0, 11]);

    assert!(read_prompts(&test_tools, "docs-fix").is_empty());
    assert_eq!(read_prompts(&test_tools, "docs-fix-2").len(), 1);
}

/// A watch learns which prods it sent from every run's log. When two
/// runs logged prods of one worker, an older state number in one log
/// must not hide the newer one in the other. A review found a worker
/// prodded three times in three checks that way.
#[test]
fn check_once_keeps_newest_prod_across_runs() {
    let mut test_tools = TestTools::new();
    let older = make_watched_run(&mut test_tools);
    let newer = test_tools.path().join("herdr-hub.a");
    fs::create_dir(&newer).unwrap();
    test_tools
        .herdr
        .agents
        .push(make_agent("auto-hub-1", AgentStatus::Idle));
    let started =
        json!({"at": "2026-11-12T08:00:00Z", "event": "watch_started", "hub": "auto-hub-1"});
    append_event_line(&newer, &started);
    add_worker(&newer, WORKER);
    add_worker(older.path(), WORKER);
    test_tools.herdr.agents.push(Agent {
        state_seq: 1,
        ..make_agent(WORKER, AgentStatus::Idle)
    });
    for (run_path, state_seq) in [(newer.as_path(), 1), (older.path(), 0)] {
        let prod = json!({"at": "2026-11-12T08:05:00Z", "event": "worker_prodded",
            "name": WORKER, "state_seq": state_seq, "why": "wait ended, job done"});
        append_event_line(run_path, &prod);
    }

    check_at(&test_tools, &Zoned::now(), &[0, 11, 12]);

    assert!(read_prompts(&test_tools, WORKER).is_empty());
}

/// A worker can be added by two runs, such as when one run launched it
/// and another adopted it later. Each run keeps its own prods, so when
/// both runs checked it, it got one prod per run for each owed report.
/// It belongs to the run that added it last.
#[test]
fn check_once_prods_twice_added_worker_once() {
    let mut test_tools = TestTools::new();
    let older = make_watched_run(&mut test_tools);
    let newer = test_tools.path().join("herdr-hub.a");
    fs::create_dir(&newer).unwrap();
    test_tools
        .herdr
        .agents
        .push(make_agent("auto-hub-1", AgentStatus::Idle));
    let started =
        json!({"at": "2026-11-12T08:00:00Z", "event": "watch_started", "hub": "auto-hub-1"});
    append_event_line(&newer, &started);
    add_worker(older.path(), WORKER);
    let added = json!({"at": "2026-11-12T08:01:00Z", "event": "worker_added", "name": WORKER});
    append_event_line(&newer, &added);
    test_tools
        .herdr
        .agents
        .push(make_agent(WORKER, AgentStatus::Idle));
    let start = Zoned::now();
    check_at(&test_tools, &start, &[0, 11]);
    // The prod made the worker take a turn and go idle in a new state.
    test_tools.herdr.agents.last_mut().unwrap().state_seq = 2;

    check_at(&test_tools, &start, &[12, 23, 34]);

    assert_eq!(read_prompts(&test_tools, WORKER).len(), 1);
    assert_eq!(count_events(&newer, "worker_prodded"), 1);
}

/// A hub adopts the workers it had before the watch watched only added
/// workers, and many of them reported and wait on the hub. A report
/// written before the adopt still counts, or each such worker gets a
/// prod for a report it already sent.
#[test]
fn check_once_skips_adopted_worker_already_reported() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    test_tools
        .herdr
        .agents
        .push(make_agent(WORKER, AgentStatus::Idle));
    test_tools.own_pane = Some("w1:kanban-hub-1".to_owned());
    let report = run.path().join(format!("report-{WORKER}.0800.read"));
    fs::write(&report, "PR opened.\n").unwrap();
    let name = WORKER.parse().unwrap();
    run_adopt(&test_tools.tools(), &run, &name, &Zoned::now()).unwrap();

    check_at(&test_tools, &Zoned::now(), &[0, 11]);

    assert!(read_prompts(&test_tools, WORKER).is_empty());
}

/// A worker that reported and got no message since waits on the hub,
/// such as a finished worker before `hub clean` closes it. Prodded, it
/// spends a turn and may wake the hub with a needless report. A message
/// or an add after its report means it owes a new one again, since the
/// later of the two starts the owed report.
#[test]
fn check_once_prods_only_worker_owing_report() {
    // Minutes from the start. The report is a minute old at the start.
    let cases = [
        ("reported-after-last-message", -3, -2, 0),
        ("message-after-report", -3, 0, 1),
        ("added-after-report", 0, -2, 1),
    ];
    for (case_name, added_minutes, delivered_minutes, expected_prods) in cases {
        let mut test_tools = TestTools::new();
        let run = make_watched_run(&mut test_tools);
        let start = Zoned::now();
        let added = start.timestamp() + SignedDuration::from_mins(added_minutes);
        let worker = json!({"at": added.to_string(), "event": "worker_added",
            "name": "docs-fix"});
        append_event_line(run.path(), &worker);
        test_tools
            .herdr
            .agents
            .push(make_agent("docs-fix", AgentStatus::Idle));
        let report = run.path().join("report-docs-fix.0800.read");
        fs::write(&report, "PR opened.\n").unwrap();
        age_file_one_minute(&report);
        let delivered = start.timestamp() + SignedDuration::from_mins(delivered_minutes);
        let message = json!({"at": delivered.to_string(), "event": "delivered",
            "name": "docs-fix", "id": "docs-fix.20261112-080000.1", "via": "send"});
        append_event_line(run.path(), &message);

        check_at(&test_tools, &start, &[0, 11]);

        let prompts = read_prompts(&test_tools, "docs-fix");
        assert_eq!(prompts.len(), expected_prods, "{case_name}: {prompts:?}");
    }
}

/// A worker that waits on a long job ends its turn, so nothing in its
/// chat wakes it. The watch prods it once the job's process ends, the
/// file it named changes or the deadline passes, and then drops the
/// wait, or the worker sleeps past the end of its job.
#[test]
fn check_once_prods_and_drops_ended_wait() {
    // Each case also writes the flag file, which only the file wait
    // watches.
    let cases = [
        ("pid-ended", Some(find_ended_pid()), false, 60, 1),
        ("file-changed", None, true, 60, 1),
        ("deadline-passed", Some(std::process::id()), false, 5, 6),
    ];
    for (case_name, pid, waits_for_file, deadline, minute) in cases {
        let mut test_tools = TestTools::new();
        let run = make_watched_run(&mut test_tools);
        test_tools
            .herdr
            .agents
            .push(make_agent(WORKER, AgentStatus::Idle));
        let flag = test_tools.path().join("done.flag");
        let start = Zoned::now();
        register_wait(
            &run,
            pid,
            waits_for_file.then(|| flag.clone()),
            deadline,
            &start,
        );
        fs::write(&flag, "done\n").unwrap();

        check_at(&test_tools, &start, &[minute]);

        let prompts = read_prompts(&test_tools, WORKER);
        assert_eq!(prompts.len(), 1, "{case_name}: {prompts:?}");
        assert!(
            prompts[0].starts_with("hub watch: your wait ended"),
            "{case_name}"
        );
        let wait_file = run.path().join(format!("waits/{WORKER}.json"));
        assert!(!wait_file.exists(), "{case_name}");
    }
}

/// A worker idle beside a job it registered with `hub wait` needs no
/// prod. Prodded, it would wake every 10 minutes to say the job
/// still runs.
#[test]
fn check_once_skips_idle_prod_during_wait() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    test_tools
        .herdr
        .agents
        .push(make_agent(WORKER, AgentStatus::Idle));
    let start = Zoned::now();
    register_wait(&run, Some(std::process::id()), None, 60, &start);

    check_at(&test_tools, &start, &[0, 11, 30]);

    assert!(read_prompts(&test_tools, WORKER).is_empty());
}

/// A worker blocked at an approval waits on the user even while the
/// hub's `hub next` is dead. Its pane shows "needs you" on the blocked
/// state only, so the mark goes once it works again.
#[test]
fn check_once_marks_blocked_worker() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    test_tools
        .herdr
        .agents
        .push(make_agent(WORKER, AgentStatus::Blocked));

    check_at(&test_tools, &Zoned::now(), &[0]);

    assert_eq!(
        *test_tools.herdr.marks.borrow(),
        [(format!("w1:{WORKER}"), vec![AgentStatus::Blocked])]
    );
}

/// Writes a new OpenCode database in which each session's newest reply
/// holds this many tokens of context.
fn write_context(test_tools: &TestTools, sessions: &[(&str, u64)]) {
    let path = test_tools.build_opencode_path();
    let _ = fs::remove_file(&path);
    let rows: Vec<OpenCodeRow> = sessions
        .iter()
        .map(|(session, tokens)| OpenCodeRow {
            session,
            kind: "assistant",
            updated_ms: 0,
            data: json!({"tokens": {"input": tokens, "cache": {"read": 0, "write": 0}}}),
        })
        .collect();
    write_opencode_db(&path, &rows);
}

/// A session past 150k runs out of context mid-task unless it hands
/// off, and nothing else tells a session with no hub. The watch asks at
/// 150k and again at each 20k more. Asked on every check, a session
/// could never finish its handoff. No ask marks the session "needs
/// you", since the ask goes to the session, and a mark would count it
/// among the sessions that wait on the user.
#[test]
fn check_once_asks_idle_workers_without_marking() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_007".to_owned()),
        ..make_agent(WORKER, AgentStatus::Idle)
    });
    // Each check starts a new clock, as a restarted watch does, so only
    // the saved asks keep a step from being asked twice.
    let cases = [(152_000, 1), (160_000, 1), (171_000, 2), (191_000, 3)];

    for (tokens, asks) in cases {
        write_context(&test_tools, &[("ses_007", tokens)]);

        check_at(&test_tools, &Zoned::now(), &[0]);

        let prompts = read_prompts(&test_tools, WORKER);
        assert_eq!(prompts.len(), asks, "{tokens}: {prompts:?}");
    }
    let prompts = read_prompts(&test_tools, WORKER);
    assert!(
        prompts[2].starts_with("hub watch: your context is about 191k"),
        "{prompts:?}"
    );
    assert!(test_tools.herdr.marks.borrow().is_empty());
}

/// The ask must never land mid-turn in a working session, or in a
/// hub's pane, which is the user's own chat, or in the desk, where the
/// successor would open.
#[test]
fn check_once_skips_busy_hub_desk_sessions() {
    let mut test_tools = TestTools::new();
    for (name, session, workspace, status) in [
        ("demo-kb-008-impl", "ses_008", "w1", AgentStatus::Working),
        ("kanban-hub-1", "ses_hub1", "w1", AgentStatus::Idle),
        ("notes", "ses_desk", "w9", AgentStatus::Idle),
    ] {
        test_tools.herdr.agents.push(Agent {
            session_id: Some(session.to_owned()),
            workspace_id: workspace.to_owned(),
            ..make_agent(name, status)
        });
    }
    test_tools.herdr.workspaces.push(Workspace {
        workspace_id: "w9".to_owned(),
        label: "desk".to_owned(),
    });
    write_context(
        &test_tools,
        &[
            ("ses_008", 191_000),
            ("ses_hub1", 191_000),
            ("ses_desk", 191_000),
        ],
    );

    check_at(&test_tools, &Zoned::now(), &[0]);

    for name in ["demo-kb-008-impl", "kanban-hub-1", "notes"] {
        assert!(read_prompts(&test_tools, name).is_empty(), "{name}");
    }
}

/// The ask has the session run `hub launch --successor`, which starts
/// a worker of the session's program. A session whose program cannot
/// start one, such as the user's own chat in another program, gets no
/// ask, even at 191k.
#[test]
fn check_once_skips_program_without_worker_starts() {
    for (can_start, asks) in [(true, 1), (false, 0)] {
        let mut test_tools = TestTools::new();
        test_tools.herdr.agents.push(Agent {
            session_id: Some("ses_007".to_owned()),
            ..make_agent(WORKER, AgentStatus::Idle)
        });
        let program = InMemoryProgram {
            context_tokens: Some(191_000),
            can_start,
        };
        let pi = PiProgram::new(
            PathBuf::from("unused-regent"),
            PathBuf::from("unused-pi"),
            PathBuf::from("unused-sessions"),
        );
        let tools = Tools {
            programs: Programs::new([&program, &pi]),
            ..test_tools.tools()
        };
        let notifier = test_tools.path().join("moshi-hook");
        let options = make_options(&test_tools, &notifier, 1);

        let failures = check_once(
            &tools,
            &options,
            &mut IdleClock::default(),
            &mut PhoneBackoff::default(),
            &Zoned::now(),
        )
        .unwrap();

        assert!(failures.is_empty(), "{failures:?}");
        let prompts = read_prompts(&test_tools, WORKER);
        assert_eq!(prompts.len(), asks, "can_start {can_start}: {prompts:?}");
    }
}

/// An ask that cannot go now, while the user is in the pane or after a
/// prod in the session's present Herdr state, must go at a later check.
/// Saved as sent, it would not come again until 20k more tokens, which
/// an idle session never gains.
#[test]
fn check_once_sends_held_ask_later() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_007".to_owned()),
        ..make_agent(WORKER, AgentStatus::Idle)
    });
    let prod = json!({"at": "2026-11-12T08:05:00Z", "event": "worker_prodded",
        "name": WORKER, "state_seq": 1, "why": "stalled"});
    append_event_line(run.path(), &prod);
    write_context(&test_tools, &[("ses_007", 152_000)]);
    // The user is in the pane, then leaves it in the prodded state 1,
    // then the session moves on to state 2.
    let cases = [(true, 0, 0), (false, 1, 0), (false, 2, 1)];

    for (focused, state_seq, asks) in cases {
        let worker = test_tools.herdr.agents.last_mut().unwrap();
        worker.focused = focused;
        worker.state_seq = state_seq;

        check_at(&test_tools, &Zoned::now(), &[0]);

        let prompts = read_prompts(&test_tools, WORKER);
        assert_eq!(prompts.len(), asks, "state {state_seq}: {prompts:?}");
    }
}

/// A report the hub was never told about means no `hub next` ran for
/// 10 minutes, as when reports sat unread until the user asked. The
/// hub hears of it from its next `hub next`, which reads the
/// `report_missed` event, once per report version. Nothing types into
/// the hub's pane, which may be the user's own chat.
#[test]
fn check_once_records_missed_report_without_typing() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    fs::write(run.path().join("report-docs-fix.md"), "PR opened.\n").unwrap();

    check_at(&test_tools, &Zoned::now(), &[0, 11, 12]);

    let missed: Vec<Value> = read_events(run.path())
        .into_iter()
        .filter(|event| event["event"] == "report_missed")
        .collect();
    assert_eq!(missed.len(), 1, "{missed:?}");
    assert_eq!(missed[0]["name"], "docs-fix");
    assert!(test_tools.herdr.prompts.borrow().is_empty());
}

/// With the run's hub gone from Herdr, no `hub next` will ever print a
/// missed report, so the user's phone hears of it once. While the hub
/// runs, the phone stays quiet, since the hub hears of it. A report a
/// day old sends nothing, since old run folders keep unread reports
/// from hubs closed long ago and would buzz the phone at every start.
#[test]
fn check_once_phones_only_when_hub_gone() {
    let cases = [
        ("hub-gone-report-11-minutes-old", false, 0, 1),
        ("hub-gone-report-a-day-old", false, 25 * 60, 0),
        ("hub-running", true, 0, 0),
    ];
    for (case_name, hub_runs, extra_minutes, expected_calls) in cases {
        let mut test_tools = TestTools::new();
        let run = make_watched_run(&mut test_tools);
        if !hub_runs {
            test_tools.herdr.agents.clear();
        }
        let notifier = test_tools.write_script("moshi-hook", "", "", 0);
        let report = run.path().join("report-docs-fix.md");
        fs::write(&report, "PR opened.\n").unwrap();
        let written = SystemTime::now() - Duration::from_secs(60 * extra_minutes);
        File::options()
            .write(true)
            .open(&report)
            .unwrap()
            .set_modified(written)
            .unwrap();

        check_at(&test_tools, &Zoned::now(), &[11, 12]);

        let calls = read_script_calls(&notifier);
        assert_eq!(calls.len(), expected_calls, "{case_name}: {calls:?}");
        if let Some(call) = calls.first() {
            assert_eq!(call[5], "kanban-hub-1 is gone", "{case_name}");
        }
    }
}

/// Approves an auto run of one card, DEMO-KB-001, at APPROVED, such as
/// `2026-11-20 12:00` in UTC, as `hub auto approve` writes it, with no
/// worker started.
fn write_approved_run(run: &RunFolder, approved: &str) {
    fs::write(
        run.path().join("approved.md"),
        format!(
            "# Auto run 3 approved\n\nApproved: {approved}\n\n# Auto run 3\n\n## Run\n\
             - DEMO-KB-001 demo: retry\n"
        ),
    )
    .unwrap();
}

/// An auto run once stalled for three hours while nothing told the
/// user. An auto run whose card has no worker must reach the phone once
/// the stall lasts 15 minutes, with the run and the card named, then at
/// most once an hour, so the alert neither waits nor nags. The run is
/// approved just before midnight, since overnight auto runs are the
/// usual kind.
#[test]
fn check_once_phones_stall_at_most_hourly() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    write_approved_run(&run, "2026-11-19 23:55");
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);
    let start = make_time("2026-11-20T00:05:00+00:00[UTC]");

    check_at(&test_tools, &start, &[0, 5, 30, 66]);

    let calls = read_script_calls(&notifier);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0][5], "Auto run 3 stalled");
    assert_eq!(
        calls[0][6],
        "Stalled since 23:55: DEMO-KB-001, not started (0 of 1 cards done)"
    );
}

/// Old run folders stay on disk for days, so a run approved more than
/// 24 hours ago must never buzz the phone, or every old run with a card
/// left over would alert each hour.
#[test]
fn check_once_ignores_stall_of_old_run() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    write_approved_run(&run, "2026-11-19 08:00");
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);

    check_at(
        &test_tools,
        &make_time("2026-11-20T09:00:00+00:00[UTC]"),
        &[0],
    );

    assert!(read_script_calls(&notifier).is_empty());
}

/// After the auto hub's end brief, cards parked on a question have
/// stopped, not stalled. The watch must not buzz the phone for such a
/// run, or it would nag each hour after every run that ends on one.
#[test]
fn check_once_skips_phone_after_end_brief() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    write_approved_run(&run, "2026-11-20 12:00");
    fs::write(run.path().join("report-auto-hub-3.md"), "End brief\n").unwrap();
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);

    check_at(
        &test_tools,
        &make_time("2026-11-20T13:00:00+00:00[UTC]"),
        &[0, 66],
    );

    assert!(read_script_calls(&notifier).is_empty());
}

/// Moshi refuses pushes past its rate limit, and the phone alert is
/// the only word the user gets when no hub runs. A refused alert must
/// stay unrecorded and go again once the backoff ends, or it is lost.
/// Asking at each poll before then only meets more refusals.
#[test]
fn check_once_retries_refused_alert_after_backoff() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    test_tools.herdr.agents.clear();
    let report = run.path().join("report-docs-fix.md");
    fs::write(&report, "PR opened.\n").unwrap();
    let refusing = test_tools.write_script("moshi-hook", "", "rate limit reached", 1);
    let options = make_options(&test_tools, &refusing, 1);
    let mut clock = IdleClock::default();
    let mut backoff = PhoneBackoff::default();
    let tools = test_tools.tools();
    let make_time_at_minute = |minutes: i64, seconds: i64| {
        Zoned::now()
            .checked_add(SignedDuration::from_mins(minutes) + SignedDuration::from_secs(seconds))
            .unwrap()
    };

    let refused = check_once(
        &tools,
        &options,
        &mut clock,
        &mut backoff,
        &make_time_at_minute(11, 0),
    )
    .unwrap();
    test_tools.write_script("moshi-hook", "", "", 0);
    let held = check_once(
        &tools,
        &options,
        &mut clock,
        &mut backoff,
        &make_time_at_minute(11, 5),
    )
    .unwrap();
    let calls_while_held = read_script_calls(&refusing).len();
    let alerted_while_held = count_events(run.path(), "phone_alerted");
    let sent = check_once(
        &tools,
        &options,
        &mut clock,
        &mut backoff,
        &make_time_at_minute(16, 5),
    )
    .unwrap();

    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(held.is_empty(), "{held:?}");
    assert_eq!((calls_while_held, alerted_while_held), (1, 0));
    assert!(sent.is_empty(), "{sent:?}");
    assert_eq!(read_script_calls(&refusing).len(), 2);
    assert_eq!(count_events(run.path(), "phone_alerted"), 1);
}

/// Another machine's worker can carry a card key in its name and show
/// in this machine's Herdr list as local. Prodded by this watch, it
/// wakes again and again with nothing to report. Only a worker that
/// `hub launch` or `hub adopt` added to the run gets a prod, whatever
/// its name.
#[test]
fn check_once_prods_only_added_workers() {
    for (case_name, added, expected_prods) in [("added", true, 1), ("card-name-only", false, 0)] {
        let mut test_tools = TestTools::new();
        let run = make_watched_run(&mut test_tools);
        if added {
            add_worker(run.path(), WORKER);
        }
        test_tools
            .herdr
            .agents
            .push(make_agent(WORKER, AgentStatus::Idle));

        check_at(&test_tools, &Zoned::now(), &[0, 11]);

        let prompts = read_prompts(&test_tools, WORKER);
        assert_eq!(prompts.len(), expected_prods, "{case_name}: {prompts:?}");
    }
}

/// A prod typed while the user is in the worker's pane lands in the
/// middle of what the user types. The watch holds it until the user
/// leaves the pane.
#[test]
fn check_once_skips_prod_while_pane_focused() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    test_tools.herdr.agents.push(Agent {
        focused: true,
        ..make_agent(WORKER, AgentStatus::Idle)
    });

    check_at(&test_tools, &Zoned::now(), &[0, 11]);

    assert!(read_prompts(&test_tools, WORKER).is_empty());
}

/// A Herdr failure in one check goes to the log and leaves the watch
/// running. A watch that ended on it would leave every worker unwatched
/// until systemd or a worker's report starts it again.
#[test]
fn run_watch_logs_herdr_error_then_continues() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    test_tools
        .herdr
        .agents
        .push(make_agent(WORKER, AgentStatus::Blocked));
    let no_server = HerdrError::Failed("herdr: no server at /run/herdr.sock".to_owned());
    test_tools.herdr.fail_next("list_agents", no_server);
    let options = make_options(&test_tools, Path::new("moshi-hook"), 2);
    let mut log = Vec::new();

    run_watch(&test_tools.tools(), &options, &mut log).unwrap();

    assert_eq!(
        String::from_utf8(log).unwrap(),
        "hub watch: herdr: no server at /run/herdr.sock\n"
    );
    // The second check and the mark sync each mark the blocked worker,
    // since the fake Herdr does not show a mark it was asked to set.
    let worker_pane = format!("w1:{WORKER}");
    let marks = test_tools.herdr.marks.borrow();
    let marked_panes: Vec<&str> = marks.iter().map(|(pane, _)| pane.as_str()).collect();
    assert_eq!(marked_panes, [worker_pane.as_str(), worker_pane.as_str()]);
}

/// A "needs you" mark with no wait behind it sends the user to a pane
/// that needs nothing. The watch clears it in its first check, so no
/// command has to run for the mark to go.
#[test]
fn run_watch_clears_mark_without_wait() {
    let mut test_tools = TestTools::new();
    make_watched_run(&mut test_tools);
    test_tools.herdr.agents.push(Agent {
        marked: true,
        marked_on_idle_or_done: true,
        ..make_agent("lint-fix", AgentStatus::Idle)
    });
    // The first pass ran on this PC before, so this mark is stale.
    let waits = json!({"migrated": true, "next_id": 1, "waits": []});
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("session-waits.json"), waits.to_string()).unwrap();
    let options = make_options(&test_tools, Path::new("moshi-hook"), 1);
    let mut log = Vec::new();

    run_watch(&test_tools.tools(), &options, &mut log).unwrap();

    assert_eq!(*test_tools.herdr.cleared.borrow(), ["w1:lint-fix"]);
}

/// Runs one watch check on this machine, with `kanban-hub-1`, and a
/// saved machine `laptop` whose Herdr has no `pde.hub` plugin, with
/// `kanban-hub-29`, `laptop_agents` and a desk.
fn run_watch_with_laptop(laptop_agents: Vec<Agent>) -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-1", AgentStatus::Idle));
    let laptop = InMemoryHerdr {
        agents: [
            vec![make_agent("kanban-hub-29", AgentStatus::Idle)],
            laptop_agents,
        ]
        .concat(),
        workspaces: vec![Workspace {
            workspace_id: "w9".to_owned(),
            label: "desk".to_owned(),
        }],
        ..InMemoryHerdr::default()
    };
    test_tools
        .herdr
        .machines
        .insert("laptop".to_owned(), laptop);
    let options = make_options(&test_tools, Path::new("moshi-hook"), 1);
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();
    test_tools
}

/// Herdr drops every pane's tags and the desk row when its server
/// restarts. A saved machine whose Herdr has no `pde.hub` plugin has
/// only this watch to put them back. A hub or desk left out, here or
/// there, stays missing from the user's "go to" list. This machine,
/// which lists saved machines, sorts first as place 0.
#[test]
fn run_watch_restores_dropped_hubs_and_desks() {
    let test_tools = run_watch_with_laptop(Vec::new());

    assert_eq!(
        *test_tools.herdr.tagged_hubs.borrow(),
        [("w1:kanban-hub-1".to_owned(), "1-hub-0".to_owned())]
    );
    assert_eq!(test_tools.herdr.agent_filters.get(), 1);
    let laptop = &test_tools.herdr.machines["laptop"];
    assert_eq!(
        *laptop.tagged_hubs.borrow(),
        [("w1:kanban-hub-29".to_owned(), "1-hub-1".to_owned())]
    );
    assert_eq!(
        *laptop.desk_agents.borrow(),
        [("w9:p-board".to_owned(), "2-desk-1-00".to_owned())]
    );
}

/// A saved machine whose own pass tagged a front hub, here one with no
/// name, keeps it, and its older `kanban-hub-29` stays untagged.
/// Otherwise that pass clears the tag this watch sets, and the two
/// retag each other's hubs forever.
#[test]
fn run_watch_keeps_remote_front_hub() {
    let front_hub = Agent {
        name: String::new(),
        pane_id: "w2:p1".to_owned(),
        go_to: Some("1-hub-1".to_owned()),
        ..make_agent("", AgentStatus::Idle)
    };

    let test_tools = run_watch_with_laptop(vec![front_hub]);

    let laptop = &test_tools.herdr.machines["laptop"];
    assert!(laptop.tagged_hubs.borrow().is_empty());
    assert!(laptop.go_to_writes.borrow().is_empty());
}

/// Writes `update.json` in the state folder, as `pde-installer update`
/// does.
fn write_update_result(test_tools: &TestTools, result: &str, reason: &str, checked_at: &str) {
    let update = json!({
        "result": result,
        "commit": "3f9c2e1a",
        "reason": reason,
        "checked_at": checked_at,
    });
    fs::write(
        test_tools.state_folder().join("update.json"),
        update.to_string(),
    )
    .unwrap();
}

/// A timer runs `pde-installer update` with no one watching, so the
/// phone is the only place a failed update shows. The same failure
/// every hour must not buzz the phone each time, even after the watch
/// restarts, and a failure after an install is news again.
#[test]
fn run_watch_phones_once_per_failed_update() {
    let test_tools = TestTools::new();
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);
    let options = make_options(&test_tools, &notifier, 2);
    let reason = "install: apt needs sudo";
    let mut log = Vec::new();

    // The same failure an hour later, after a restart, is no news.
    write_update_result(&test_tools, "failed", reason, "2026-11-13T08:30:00Z");
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();
    write_update_result(&test_tools, "failed", reason, "2026-11-13T09:30:00Z");
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();
    // An install in between makes the same failure news again.
    write_update_result(&test_tools, "installed", "", "2026-11-13T10:30:00Z");
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();
    write_update_result(&test_tools, "failed", reason, "2026-11-13T11:30:00Z");
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();

    let notice = [
        "notify",
        "--strict",
        "--source",
        "hub",
        "--title",
        "pde-installer update failed",
        reason,
    ];
    assert_eq!(read_script_calls(&notifier), [notice, notice]);
    assert!(log.is_empty(), "{}", String::from_utf8_lossy(&log));
}

/// Adds the idle session `name` to Herdr and flags it, as
/// `hub flag <name>` does.
fn add_flagged_session(test_tools: &mut TestTools, name: &str) {
    test_tools
        .herdr
        .agents
        .push(make_agent(name, AgentStatus::Idle));
    let name: AgentName = name.parse().unwrap();
    let now = make_time_1830();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "needs the API key",
        true,
        None,
        &now,
    )
    .unwrap();
}

/// While the user is away, the phone is the only place a new wait
/// shows, so each one must reach it once. While the user is here, and
/// for the waits listed when they leave, the phone stays quiet, or the
/// user learns to ignore it.
#[test]
fn run_watch_phones_new_waits_while_away() {
    let mut test_tools = TestTools::new();
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);
    let options = make_options(&test_tools, &notifier, 1);
    let mut log = Vec::new();

    // Two waits filed while the user is here send nothing.
    add_flagged_session(&mut test_tools, "docs-fix");
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();
    add_flagged_session(&mut test_tools, "pr-143-review");
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();
    // The first check after the user leaves finds only waits they saw.
    run_away(&test_tools.tools(), &make_time_1830()).unwrap();
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();
    // A wait filed while away is sent at the next check, and only then.
    add_flagged_session(&mut test_tools, "deploy-notes");
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();
    run_watch(&test_tools.tools(), &options, &mut log).unwrap();

    let notice = [
        "notify",
        "--strict",
        "--source",
        "hub",
        "--title",
        "1 new wait",
        "deploy-notes needs the API key",
    ];
    assert_eq!(read_script_calls(&notifier), [notice]);
    assert!(log.is_empty(), "{}", String::from_utf8_lossy(&log));
}

/// Moshi refuses pushes past its rate limit. A wait whose notice was
/// refused must stay unrecorded, or it never reaches the phone.
#[test]
fn run_watch_resends_wait_notice_after_refusal() {
    let mut test_tools = TestTools::new();
    let notifier = test_tools.write_script("moshi-hook", "", "rate limit reached", 1);
    let options = make_options(&test_tools, &notifier, 1);
    run_away(&test_tools.tools(), &make_time_1830()).unwrap();
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();

    add_flagged_session(&mut test_tools, "deploy-notes");
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();
    test_tools.write_script("moshi-hook", "", "", 0);
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();

    let notice = [
        "notify",
        "--strict",
        "--source",
        "hub",
        "--title",
        "1 new wait",
        "deploy-notes needs the API key",
    ];
    assert_eq!(read_script_calls(&notifier), [notice, notice]);
}

/// Gives the card `DEMO-KB-001` one open question, a wait that the
/// board read lists only while the card read works.
fn add_card_question(test_tools: &mut TestTools) {
    let key = "DEMO-KB-001";
    test_tools
        .cards
        .stages
        .insert(key.to_owned(), Stage::Active);
    let item = OpenItem {
        number: 1,
        asked: None,
        text: "Deploy tonight?".to_owned(),
        lines: vec!["- A. Yes.".to_owned(), "- B. No.".to_owned()],
    };
    let note = CardNote {
        project: "Demo".to_owned(),
        open_questions: vec![item],
        ..CardNote::default()
    };
    test_tools.cards.card_notes.insert(key.to_owned(), note);
}

/// A card read can fail now and then, such as when it times out.
/// That pass's list may be short, so it must send and drop nothing, or
/// the next good read sends the card's old question as new.
#[test]
fn run_watch_skips_notice_on_card_failure() {
    let mut test_tools = TestTools::new();
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);
    let options = make_options(&test_tools, &notifier, 1);
    add_card_question(&mut test_tools);
    run_away(&test_tools.tools(), &make_time_1830()).unwrap();
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();

    add_flagged_session(&mut test_tools, "deploy-notes");
    test_tools.cards.read_error = Some("card: no default vault".to_owned());
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();
    test_tools.cards.read_error = None;
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();

    let notice = [
        "notify",
        "--strict",
        "--source",
        "hub",
        "--title",
        "1 new wait",
        "deploy-notes needs the API key",
    ];
    assert_eq!(read_script_calls(&notifier), [notice]);
}

/// Moshi refuses pushes past its rate limit, so a refused update notice
/// must not go again at each poll. It must stay unremembered, or the
/// only word of a skipped update is lost. A restarted watch sends it,
/// and its later polls never send it again.
#[test]
fn run_watch_backs_off_refused_update_notice() {
    let test_tools = TestTools::new();
    let reason = "the checkout is on feat, not main";
    write_update_result(&test_tools, "skipped", reason, "2026-11-13T08:30:00Z");
    let refusing = test_tools.write_script("moshi-hook", "", "rate limit reached", 1);
    let options = make_options(&test_tools, &refusing, 3);

    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();
    let calls_after_refusal = read_script_calls(&refusing).len();
    test_tools.write_script("moshi-hook", "", "", 0);
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();

    assert_eq!(calls_after_refusal, 1);
    assert_eq!(read_script_calls(&refusing).len(), 2);
}

/// OpenCode's background service can hand a tool command the
/// `HERDR_PANE_ID` of another pane. The hub is found by its own session
/// instead. Named from the pane, a worker would count as the run's
/// hub and the real hub as a worker.
#[test]
fn run_watch_start_trusts_session_over_pane() {
    let mut test_tools = TestTools::new();
    let run = make_run_folder(&test_tools);
    for (name, session) in [("kanban-hub-1", "ses_hub1"), ("docs-fix", "ses_docs1")] {
        test_tools.herdr.agents.push(Agent {
            session_id: Some(session.to_owned()),
            ..make_agent(name, AgentStatus::Idle)
        });
    }
    test_tools.own_pane = Some("w1:docs-fix".to_owned());
    test_tools.own_session = Some(make_opencode_session("ses_hub1"));
    let _lock = hold_watch_lock(&test_tools);
    let start = WatchStart {
        program: PathBuf::from("/usr/local/bin/hub"),
        runs_folder: test_tools.path().to_owned(),
    };

    let outcome = run_watch_start(&test_tools.tools(), &run, &start, &Zoned::now()).unwrap();

    assert_eq!(
        outcome.lines,
        ["hub watch runs; it watches the workers of kanban-hub-1"]
    );
    assert_eq!(read_events(run.path())[0]["hub"], "kanban-hub-1");
}

/// Starting the watch rewrites `.recorded-hub.json`, so it must keep
/// the hub's program, or a later `hub` loses a Pi hub's record.
#[test]
fn run_watch_start_records_hub_program() {
    let mut test_tools = TestTools::new();
    let run = make_run_folder(&test_tools);
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_hub1".to_owned()),
        ..make_agent("kanban-hub-1", AgentStatus::Idle)
    });
    test_tools.own_session = Some(make_opencode_session("ses_hub1"));
    let _lock = hold_watch_lock(&test_tools);
    let start = WatchStart {
        program: PathBuf::from("/usr/local/bin/hub"),
        runs_folder: test_tools.path().to_owned(),
    };

    run_watch_start(&test_tools.tools(), &run, &start, &Zoned::now()).unwrap();

    let path = run.path().join(".recorded-hub.json");
    let record: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(record["session_id"], "ses_hub1");
    assert_eq!(record["program"], "opencode");
}

/// A watch that died comes back at a worker's next `hub report` or
/// `hub wait`. On a machine without the systemd unit, nothing else
/// starts it.
#[test]
fn restart_stopped_watch_starts_watch_again() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    let program = test_tools.write_script("hub", "", "", 0);

    let line = restart_stopped_watch(&run, test_tools.state_folder(), &program);

    assert_eq!(line.as_deref(), Some("hub watch restarted"));
    assert_eq!(wait_for_script_calls(&program), [["watch", "run"]]);
}

/// A report in a folder with no hub, such as a handoff folder or a
/// test's folder, starts no watch. Each such start would leave a
/// process that never ends.
#[test]
fn restart_stopped_watch_skips_run_without_hub() {
    let test_tools = TestTools::new();
    let run = make_run_folder(&test_tools);
    let program = test_tools.write_script("hub", "", "", 0);

    let line = restart_stopped_watch(&run, test_tools.state_folder(), &program);

    assert_eq!(line, None);
    assert!(read_script_calls(&program).is_empty());
}

/// The watch must outlive the harness command that started it.
/// OpenCode and Claude Code stop a command by signalling its process
/// group, so a watch left in that group would stop with no notice. The
/// test reads the program's output from the log, so output that misses
/// the log fails it too.
#[test]
fn start_in_background_leads_own_process_group() {
    let folder = TempFolder::new();
    let log = folder.path().join("watch.log");
    let args: [OsString; 2] = ["-c".into(), "echo $$ $(ps -o pgid= -p $$)".into()];

    let mut child = start_in_background(Path::new("/bin/sh"), &args, &log).unwrap();
    child.wait().unwrap();

    let written = fs::read_to_string(&log).unwrap();
    let ids: Vec<&str> = written.split_whitespace().collect();
    assert_eq!(ids.len(), 2, "{written}");
    assert_eq!(ids[0], ids[1], "{written}");
}
