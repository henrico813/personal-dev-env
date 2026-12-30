//! Tests of `hub watch`.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use hub::external::cards::{CardNote, OpenItem, Stage};
use hub::external::herdr::{Agent, AgentStatus, HerdrError, Workspace};
use hub::layout::needs_you::run_flag;
use hub::presence::run_away;
use hub::shared::AgentName;
use hub::watch::jobs::{JobPaths, RunBy, run_job};
use hub::watch::{WatchStart, run_watch, run_watch_start};
use jiff::{Timestamp, Zoned};
use serde_json::{Value, json};
use signal_hook::consts::SIGTERM;

use crate::common::{
    InMemoryHerdr, TempFolder, TestTools, make_agent, make_opencode_session, make_time,
    make_time_1830, read_events, read_script_calls,
};
use crate::watch::{
    NOW, WORKER, add_worker, format_run_line, make_options, make_run_folder, make_watched_run,
    read_alert_titles, write_job_file,
};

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

/// Runs job `demo` at `NOW` by hand, with no signal caught.
fn run_demo(paths: &JobPaths, notifier: &Path) -> Vec<String> {
    let now: Timestamp = make_time(NOW).timestamp();
    let stop = AtomicUsize::new(0);
    run_job(paths, notifier, "demo", RunBy::Hand, now, &stop)
        .unwrap()
        .lines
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

/// Holds this machine's watch lock as a running watch does, so nothing
/// starts another.
fn hold_watch_lock(test_tools: &TestTools) -> File {
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    let lock = File::create(folder.join("watch.lock")).unwrap();
    lock.lock().unwrap();
    lock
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
