//! Tests of `hub watch`.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use hub::external::cards::{CardBoardCounts, CardNote, OpenItem, Stage};
use hub::external::herdr::{Agent, AgentStatus, HerdrError, Workspace};
use hub::layout::needs_you::run_flag;
use hub::presence::run_away;
use hub::shared::AgentName;
use hub::shared::run_folder::RunFolder;
use hub::watch::jobs::{JobPaths, RunBy, run_job};
use hub::watch::wakeups::run_watch_wake;
use hub::watch::{WatchOptions, WatchStart, run_watch, run_watch_start};
use jiff::{SignedDuration, Timestamp, Zoned};
use serde_json::{Value, json};
use signal_hook::consts::SIGTERM;

use crate::commands::wait_for_script_calls;
use crate::common::{
    InMemoryHerdr, ListedFacts, TempFolder, TestTools, commit_file, make_agent, make_card_repo,
    make_opencode_session, make_time, make_time_1830, read_events, read_script_calls, run_git,
};
use crate::watch::{
    NOW, WORKER, add_worker, append_event_line, format_run_line, make_options, make_run_folder,
    make_watched_run, read_alert_titles, write_job_file,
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

/// The card of the worker `WORKER`.
const WORKER_CARD: &str = "DEMO-KB-007";

/// Makes a run whose hub runs, with the worker `WORKER` on the active
/// card `WORKER_CARD`, which links pull request 2 of demo/app.
fn make_run_with_card_worker(test_tools: &mut TestTools) -> RunFolder {
    let run = make_watched_run(test_tools);
    add_worker(run.path(), WORKER);
    let worker = make_agent(WORKER, AgentStatus::Working);
    test_tools.herdr.agents.push(worker);
    let stages = &mut test_tools.cards.stages;
    stages.insert(WORKER_CARD.to_owned(), Stage::Active);
    let note = CardNote {
        project: "Demo".to_owned(),
        prs: vec!["https://github.com/demo/app/pull/2".to_owned()],
        ..CardNote::default()
    };
    let notes = &mut test_tools.cards.card_notes;
    notes.insert(WORKER_CARD.to_owned(), note);
    run
}

/// Saves pull request 2 of demo/app as the one open pull request the
/// board reads, in a list `prs` fetched now, with one check of this
/// conclusion, such as `FAILURE`.
fn save_pull_request_check(test_tools: &TestTools, conclusion: &str) {
    save_pull_request_check_at(test_tools, conclusion, Timestamp::now());
}

/// Saves the list of `save_pull_request_check` as fetched at `fetched`.
fn save_pull_request_check_at(test_tools: &TestTools, conclusion: &str, fetched: Timestamp) {
    let check = json!({"__typename": "CheckRun", "status": "COMPLETED", "conclusion": conclusion});
    let list = json!({"fetchedAt": fetched.to_string(), "pullRequests": [{
        "number": 2,
        "title": "Demo change",
        "repository": {"nameWithOwner": "demo/app"},
        "statusCheckRollup": [check],
    }]});
    fs::create_dir_all(test_tools.pr_list.parent().unwrap()).unwrap();
    fs::write(&test_tools.pr_list, list.to_string()).unwrap();
}

/// Saves the merge request `aa0001`, which the session `filer` filed,
/// in this state, changed now so it has not expired.
fn save_request_state(test_tools: &TestTools, filer: &str, state: &str) {
    let request = json!({
        "id": "aa0001",
        "version": 1,
        "state": state,
        "card": {"action": "merge", "target": "#20", "where": "demo/app"},
        "updated": Timestamp::now().to_string(),
        "pane_id": make_agent(filer, AgentStatus::Working).pane_id,
    });
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir_all(&requests).unwrap();
    fs::write(requests.join("aa0001.json"), request.to_string()).unwrap();
}

/// Returns the `wakeup` of each `wakeup_handed` event in the run's log,
/// which the run's `hub next` prints one line for.
fn read_handed_wakeups(run: &RunFolder) -> Vec<Value> {
    let events = read_events(run.path());
    let handed = events
        .iter()
        .filter(|event| event["event"] == "wakeup_handed");
    handed.map(|event| event["wakeup"].clone()).collect()
}

/// Runs one scan of `hub watch wake` at this moment. The board read
/// reads the clock itself, so the tests use the real time.
fn scan_for_wakeups(test_tools: &TestTools) {
    scan_for_wakeups_at(test_tools, &Zoned::now());
}

/// Runs one scan of `hub watch wake` at `now`.
fn scan_for_wakeups_at(test_tools: &TestTools, now: &Zoned) {
    let runs_folder = test_tools.path();
    run_watch_wake(&test_tools.tools(), runs_folder, now, &mut Vec::new()).unwrap();
}

/// Makes the todo card `key` ready to start, with one criterion.
fn add_ready_card(test_tools: &mut TestTools, key: &str) {
    let stages = &mut test_tools.cards.stages;
    stages.insert(key.to_owned(), Stage::Todo);
    let ready = ListedFacts {
        first_criterion: "The list shows ready cards".to_owned(),
        depends_on: Vec::new(),
    };
    let facts = &mut test_tools.cards.listed_facts;
    facts.insert(key.to_owned(), ready);
}

/// Sets how many of the 3 worker slots `card board` counts as taken.
fn set_active_cards(test_tools: &mut TestTools, active: u32) {
    test_tools.cards.board = Some(CardBoardCounts {
        active,
        in_review: 0,
        active_limit: 3,
        in_review_limit: 6,
    });
}

/// Makes a second run folder, `herdr-hub.a-first`, whose log names
/// `hub` at `at`. Its folder name sorts before the run of
/// `make_watched_run`.
fn make_earlier_sorting_run(test_tools: &TestTools, hub: &str, at: &str) -> RunFolder {
    let path = test_tools.path().join("herdr-hub.a-first");
    fs::create_dir(&path).unwrap();
    let started = json!({"at": at, "event": "watch_started", "hub": hub});
    append_event_line(&path, &started);
    RunFolder::open(&path).unwrap()
}

/// The wakeup for the failed checks of the pull request `WORKER_CARD`
/// links.
fn make_failed_check_wakeup() -> Value {
    json!({
        "kind": "pr_check_failed",
        "card": WORKER_CARD,
        "repo": "demo/app",
        "pr": 2,
    })
}

/// A check that still fails a minute later must not print again, or
/// the hub's chat fills with one line a minute.
#[test]
fn run_watch_wake_hands_failed_check_once() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);

    // Each scan is a new process that starts from the saved file.
    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_failed_check_wakeup()]);
}

/// A failed check must go to the run that added the card's worker
/// last, since the hub of another run cannot fix that worker's pull
/// request.
#[test]
fn run_watch_wake_hands_check_to_owner() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    // Another running hub's run sorts first and added the worker a day
    // before, as a run does that handed the card on. Its newest worker
    // is on another card.
    let other_hub = make_agent("kanban-hub-2", AgentStatus::Idle);
    test_tools.herdr.agents.push(other_hub);
    let other = make_earlier_sorting_run(&test_tools, "kanban-hub-2", "2026-11-11T08:00:00Z");
    let added = json!({"at": "2026-11-11T08:00:00Z", "event": "worker_added", "name": WORKER});
    append_event_line(other.path(), &added);
    let added =
        json!({"at": "2026-11-13T08:00:00Z", "event": "worker_added", "name": "demo-kb-009-impl"});
    append_event_line(other.path(), &added);

    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_failed_check_wakeup()]);
    assert_eq!(read_handed_wakeups(&other), [] as [Value; 0]);
}

/// Adds the active card `key`, whose note links `prs`, and its worker
/// `<key in lower case>-impl`, which works in the run.
fn add_card_with_worker(test_tools: &mut TestTools, run: &RunFolder, key: &str, prs: &[&str]) {
    let worker = format!("{}-impl", key.to_lowercase());
    add_worker(run.path(), &worker);
    let agent = make_agent(&worker, AgentStatus::Working);
    test_tools.herdr.agents.push(agent);
    test_tools
        .cards
        .stages
        .insert(key.to_owned(), Stage::Active);
    let note = CardNote {
        project: "Demo".to_owned(),
        prs: prs.iter().map(|pr| (*pr).to_owned()).collect(),
        ..CardNote::default()
    };
    test_tools.cards.card_notes.insert(key.to_owned(), note);
}

/// A failed check must go only to the card that links the pull
/// request, or the hub sends another card's worker after it.
#[test]
fn run_watch_wake_skips_unlinked_card() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    // This card sorts first and links no pull request.
    add_card_with_worker(&mut test_tools, &run, "DEMO-KB-001", &[]);

    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_failed_check_wakeup()]);
}

/// Two cards can link one pull request, such as a fix and its review.
/// The hub fixes it once, so two lines would send two workers after
/// one failure. A card no session works on must not take the line.
#[test]
fn run_watch_wake_hands_shared_check_once() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    let link = "https://github.com/demo/app/pull/2";
    add_card_with_worker(&mut test_tools, &run, "DEMO-KB-001", &[link]);
    // This card sorts first, links the pull request and has no worker.
    let stages = &mut test_tools.cards.stages;
    stages.insert("DEMO-KB-000".to_owned(), Stage::Active);
    let note = CardNote {
        project: "Demo".to_owned(),
        prs: vec![link.to_owned()],
        ..CardNote::default()
    };
    let notes = &mut test_tools.cards.card_notes;
    notes.insert("DEMO-KB-000".to_owned(), note);

    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run).len(), 1);
}

/// A card read can fail now and then, such as when it times out. That
/// scan sees no card, so it must hand and clear nothing, or the next
/// good scan hands the same failed check again.
#[test]
fn run_watch_wake_skips_failed_card_read() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    save_pull_request_check(&test_tools, "FAILURE");

    scan_for_wakeups(&test_tools);
    test_tools.cards.read_error = Some("card: no default vault".to_owned());
    scan_for_wakeups(&test_tools);
    test_tools.cards.read_error = None;
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_failed_check_wakeup()]);
}

/// A pull request that fails again after a fix is a new failure, so
/// the hub must hear of it again, or the second break stays unseen.
#[test]
fn run_watch_wake_hands_check_failing_again() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);

    for conclusion in ["FAILURE", "SUCCESS", "FAILURE"] {
        save_pull_request_check(&test_tools, conclusion);
        scan_for_wakeups(&test_tools);
    }

    let failed = make_failed_check_wakeup();
    assert_eq!(read_handed_wakeups(&run), [failed.clone(), failed]);
}

/// A pull request can fail for weeks while its card is parked. The
/// file cuts other entries after 7 days, so a failure must keep its
/// entry, or its line prints again each week.
#[test]
fn run_watch_wake_hands_lasting_failure_once() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);

    // Two scans, since the cut runs after a scan finds the failures.
    let later = Zoned::now().checked_add(SignedDuration::from_hours(8 * 24));
    let later = later.unwrap();
    save_pull_request_check_at(&test_tools, "FAILURE", later.timestamp());
    scan_for_wakeups_at(&test_tools, &later);
    scan_for_wakeups_at(&test_tools, &later);

    assert_eq!(read_handed_wakeups(&run), [make_failed_check_wakeup()]);
}

/// A list the `prs` job has not refreshed for half an hour may name
/// failures that were fixed since. Handing those would send a hub
/// after checks that pass.
#[test]
fn run_watch_wake_skips_old_pr_list() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    save_pull_request_check(&test_tools, "FAILURE");

    let later = Zoned::now().checked_add(SignedDuration::from_mins(31));
    scan_for_wakeups_at(&test_tools, &later.unwrap());

    assert_eq!(read_handed_wakeups(&run), [] as [Value; 0]);
}

/// The hub that waits on a merge must hear once that the request ran.
/// A request the user approved has not run yet, so telling the hub
/// then would have it act on a merge that has not happened.
#[test]
fn run_watch_wake_hands_finished_request_once() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);

    for state in ["pending", "approved", "ran", "ran"] {
        save_request_state(&test_tools, WORKER, state);
        scan_for_wakeups(&test_tools);
    }

    assert_eq!(read_handed_wakeups(&run), [make_ran_request_wakeup()]);
}

/// The wakeup for the request of `save_request_state` once it ran.
fn make_ran_request_wakeup() -> Value {
    json!({
        "kind": "request_finished",
        "ref_id": "Aaa0001",
        "state": "ran",
        "summary": "merge #20, demo/app",
    })
}

/// A scan can read a request file while it is half written, so it does
/// not parse. The scan must keep the request it saw waiting, or its hub
/// never hears how the request finished.
#[test]
fn run_watch_wake_keeps_half_written_request() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups(&test_tools);

    let requests = test_tools.state_folder().join("approval");
    fs::write(requests.join("aa0001.json"), r#"{"id": "aa0001", "sta"#).unwrap();
    scan_for_wakeups(&test_tools);
    save_request_state(&test_tools, WORKER, "ran");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_ran_request_wakeup()]);
}

/// A hub files merge requests itself and is no worker of its run, so
/// the scan must find its run by the hub's name, or the hub never
/// hears that its own merge ran.
#[test]
fn run_watch_wake_hands_hub_request_once() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);

    for state in ["pending", "ran", "ran"] {
        save_request_state(&test_tools, "kanban-hub-1", state);
        scan_for_wakeups(&test_tools);
    }

    assert_eq!(read_handed_wakeups(&run), [make_ran_request_wakeup()]);
}

/// `hub watch start` run again moves the time the run named its hub.
/// The run that owned the request when it was filed must still hear
/// how it finished.
#[test]
fn run_watch_wake_hands_request_after_restart() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    save_request_state(&test_tools, "kanban-hub-1", "pending");
    scan_for_wakeups(&test_tools);

    let later = Timestamp::now() + SignedDuration::from_mins(1);
    let started = json!({"at": later.to_string(), "event": "watch_started", "hub": "kanban-hub-1"});
    append_event_line(run.path(), &started);
    save_request_state(&test_tools, "kanban-hub-1", "ran");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_ran_request_wakeup()]);
}

/// A worker often ends while its merge request waits for the user.
/// Its hub must still hear how the request finished, so the scan keeps
/// who filed it.
#[test]
fn run_watch_wake_hands_ended_filers_request() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups(&test_tools);

    test_tools.herdr.agents.retain(|agent| agent.name != WORKER);
    scan_for_wakeups(&test_tools);
    save_request_state(&test_tools, WORKER, "ran");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_ran_request_wakeup()]);
}

/// A worker often starts its successor while its merge request waits
/// for the user, and a run can add a worker again by the same name.
/// The run must still hear how the request finished, whether the
/// change came before or after the first scan that saw the request.
#[test]
fn run_watch_wake_hands_replaced_workers_request() {
    let successor = "demo-kb-007-impl-2";
    let cases = [
        ("successor-before-scan", 0, successor, Some(WORKER)),
        ("re-added-after-scan", 1, WORKER, None),
    ];
    for (case, scans_before_add, name, after) in cases {
        let mut test_tools = TestTools::new();
        let run = make_run_with_card_worker(&mut test_tools);
        save_request_state(&test_tools, WORKER, "pending");

        for _ in 0..scans_before_add {
            scan_for_wakeups(&test_tools);
        }
        let added = json!({"at": Timestamp::now().to_string(), "event": "worker_added",
            "name": name, "after": after});
        append_event_line(run.path(), &added);
        scan_for_wakeups(&test_tools);
        save_request_state(&test_tools, WORKER, "ran");
        scan_for_wakeups(&test_tools);

        let handed = read_handed_wakeups(&run);
        assert_eq!(handed, [make_ran_request_wakeup()], "{case}");
    }
}

/// A hub often files a merge request and then hands off, before any
/// scan saw the request. Its run must still hear how the request
/// finished, and not an ended run that once had the same hub name.
#[test]
fn run_watch_wake_hands_request_after_handoff() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    let ended = make_earlier_sorting_run(&test_tools, "kanban-hub-1", "2026-11-11T08:00:00Z");
    save_request_state(&test_tools, "kanban-hub-1", "pending");
    // The old hub's pane stays open after it hands off.
    let handoff = json!({
        "at": "2026-11-13T08:00:00Z",
        "event": "handoff",
        "old": "kanban-hub-1",
        "tab": "w1:t-kanban-hub-1",
        "new": "kanban-hub-2",
    });
    append_event_line(run.path(), &handoff);
    let new_hub = make_agent("kanban-hub-2", AgentStatus::Idle);
    test_tools.herdr.agents.push(new_hub);

    scan_for_wakeups(&test_tools);
    save_request_state(&test_tools, "kanban-hub-1", "ran");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_ran_request_wakeup()]);
    assert_eq!(read_handed_wakeups(&ended), [] as [Value; 0]);
}

/// A hub adopts an auto run once that run is over. The auto run's hub
/// stays listed until `hub clean` closes it. Its pull requests still
/// wait for the user, so the adopting hub must get their failed checks
/// and finished requests, whether or not that hub is still listed.
#[test]
fn run_watch_wake_hands_lines_to_adopter() {
    for (case, is_auto_hub_listed) in [("hub-closed", false), ("hub-still-listed", true)] {
        let mut test_tools = TestTools::new();
        let run = make_watched_run(&mut test_tools);
        let auto = make_earlier_sorting_run(&test_tools, "auto-hub-21", "2026-11-11T08:00:00Z");
        let link = "https://github.com/demo/app/pull/2";
        add_card_with_worker(&mut test_tools, &auto, "DEMO-KB-001", &[link]);
        let adopt = json!({
            "at": "2026-11-13T08:00:00Z",
            "event": "handoff",
            "old": "auto-hub-21",
            "tab": "w1:t-auto-hub-21",
            "new": "kanban-hub-1",
            "run": auto.path(),
        });
        append_event_line(run.path(), &adopt);
        if is_auto_hub_listed {
            let auto_hub = make_agent("auto-hub-21", AgentStatus::Idle);
            test_tools.herdr.agents.push(auto_hub);
        }

        save_pull_request_check(&test_tools, "FAILURE");
        save_request_state(&test_tools, "demo-kb-001-impl", "pending");
        scan_for_wakeups(&test_tools);
        save_request_state(&test_tools, "demo-kb-001-impl", "ran");
        scan_for_wakeups(&test_tools);

        let failed = json!({
            "kind": "pr_check_failed",
            "card": "DEMO-KB-001",
            "repo": "demo/app",
            "pr": 2,
        });
        let handed = read_handed_wakeups(&run);
        assert_eq!(handed, [failed, make_ran_request_wakeup()], "{case}");
    }
}

/// Adds the open run `herdr-hub.a-first` of `kanban-hub-2`, which
/// added `WORKER` a day before the run of `make_run_with_card_worker`.
fn add_run_with_older_claim(test_tools: &mut TestTools) -> RunFolder {
    let other = make_earlier_sorting_run(test_tools, "kanban-hub-2", "2026-11-11T08:00:00Z");
    let added = json!({"at": "2026-11-11T08:00:00Z", "event": "worker_added", "name": WORKER});
    append_event_line(other.path(), &added);
    let other_hub = make_agent("kanban-hub-2", AgentStatus::Idle);
    test_tools.herdr.agents.push(other_hub);
    other
}

/// Takes the hub `kanban-hub-1` out of Herdr's list, as a pane that
/// closes or restarts does, and returns it.
fn remove_first_hub(test_tools: &mut TestTools) -> Agent {
    let agents = &mut test_tools.herdr.agents;
    let hub_at = agents.iter().position(|agent| agent.name == "kanban-hub-1");
    agents.remove(hub_at.unwrap())
}

/// A hub pane that closes or restarts leaves its run out of a scan.
/// Another run with a worker of the same name never filed the request,
/// so the line must wait for the filer's run, or the wrong hub acts on
/// it and the right one never hears.
#[test]
fn run_watch_wake_waits_for_absent_run() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    let other = add_run_with_older_claim(&mut test_tools);
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups(&test_tools);

    let hub = remove_first_hub(&mut test_tools);
    save_request_state(&test_tools, WORKER, "ran");
    scan_for_wakeups(&test_tools);
    let while_away = (
        read_handed_wakeups(&other).len(),
        read_handed_wakeups(&run).len(),
    );
    test_tools.herdr.agents.push(hub);
    scan_for_wakeups(&test_tools);

    assert_eq!(while_away, (0, 0));
    assert_eq!(read_handed_wakeups(&run), [make_ran_request_wakeup()]);
}

/// A run folder deleted after its run ends drops out of every scan.
/// Another run with a worker of the same name never filed the request,
/// so it must not get the line, or the wrong hub acts on a merge it
/// knows nothing of.
#[test]
fn run_watch_wake_skips_deleted_runs_request() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    let other = add_run_with_older_claim(&mut test_tools);
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups(&test_tools);

    fs::remove_dir_all(run.path()).unwrap();
    save_request_state(&test_tools, WORKER, "ran");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&other), [] as [Value; 0]);
}

/// The owner's run can be closed at the first scan that sees a change,
/// such as while its hub's pane restarts. A run that added a worker of
/// the same name earlier does not own its failed check or its request,
/// so both must wait for the owner, or the wrong hub acts on them.
#[test]
fn run_watch_wake_waits_for_absent_owner() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    let other = add_run_with_older_claim(&mut test_tools);
    let hub = remove_first_hub(&mut test_tools);

    save_pull_request_check(&test_tools, "FAILURE");
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups(&test_tools);
    let while_away = (
        read_handed_wakeups(&other).len(),
        read_handed_wakeups(&run).len(),
    );
    test_tools.herdr.agents.push(hub);
    save_request_state(&test_tools, WORKER, "ran");
    scan_for_wakeups(&test_tools);

    assert_eq!(while_away, (0, 0));
    assert_eq!(read_handed_wakeups(&other), [] as [Value; 0]);
    let owed = [make_ran_request_wakeup(), make_failed_check_wakeup()];
    assert_eq!(read_handed_wakeups(&run), owed);
}

/// A run whose log a scan cannot read is left out of it, and that run
/// may have the latest claim on a worker. A run that added a worker of
/// the same name earlier must then get none of its lines, and the log
/// must say why the lines wait.
#[test]
fn watch_wake_holds_lines_while_log_unreadable() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    let other = add_run_with_older_claim(&mut test_tools);
    let unreadable = fs::Permissions::from_mode(0o000);
    fs::set_permissions(run.path().join("events.jsonl"), unreadable).unwrap();
    save_pull_request_check(&test_tools, "FAILURE");
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups(&test_tools);

    save_request_state(&test_tools, WORKER, "ran");
    let mut log = Vec::new();
    let tools = test_tools.tools();
    run_watch_wake(&tools, test_tools.path(), &Zoned::now(), &mut log).unwrap();

    assert_eq!(read_handed_wakeups(&other), [] as [Value; 0]);
    let log = String::from_utf8(log).unwrap();
    let run_path = run.path().display().to_string();
    assert!(log.contains(&run_path), "{log}");
}

/// Session names repeat, so a run can add a worker named like the one
/// that filed a request before. That worker never waited on the
/// request, so its hub must not hear of it.
#[test]
fn run_watch_wake_skips_worker_added_later() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    let filer = make_agent(WORKER, AgentStatus::Working);
    test_tools.herdr.agents.push(filer);
    let start = Zoned::now();
    let minutes_later = |minutes| {
        start
            .checked_add(SignedDuration::from_mins(minutes))
            .unwrap()
    };
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups_at(&test_tools, &start);

    // The run adds a worker of the filer's name, and a scan sees the
    // request still pending after that.
    let added_at = minutes_later(1).timestamp().to_string();
    let added = json!({"at": added_at, "event": "worker_added", "name": WORKER});
    append_event_line(run.path(), &added);
    scan_for_wakeups_at(&test_tools, &minutes_later(2));
    save_request_state(&test_tools, WORKER, "ran");
    scan_for_wakeups_at(&test_tools, &minutes_later(3));

    assert_eq!(read_handed_wakeups(&run), [] as [Value; 0]);
}

/// A hub starts the next card when a worker slot comes free, so it
/// must hear of the slot once. A board that stays full, or a slot that
/// stays free, must not print each minute.
#[test]
fn run_watch_wake_hands_freed_slot_once() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_ready_card(&mut test_tools, "DEMO-KB-003");

    // All 3 slots are taken for two scans, then one is free for two.
    for active in [3, 3, 2, 2] {
        set_active_cards(&mut test_tools, active);
        scan_for_wakeups(&test_tools);
    }

    let freed = json!({
        "kind": "capacity_available",
        "active": 2,
        "limit": 3,
        "ready_todo": 1,
    });
    assert_eq!(read_handed_wakeups(&run), [freed]);
}

/// A freed slot has no card, so no one hub owns it. Every running hub
/// must hear of it, or the hub that would start the next card sleeps.
#[test]
fn run_watch_wake_shares_freed_slot() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    let other = make_earlier_sorting_run(&test_tools, "kanban-hub-2", "2026-11-11T08:00:00Z");
    let other_hub = make_agent("kanban-hub-2", AgentStatus::Idle);
    test_tools.herdr.agents.push(other_hub);
    add_ready_card(&mut test_tools, "DEMO-KB-003");

    for active in [3, 2] {
        set_active_cards(&mut test_tools, active);
        scan_for_wakeups(&test_tools);
    }

    assert_eq!(read_handed_wakeups(&run).len(), 1);
    assert_eq!(read_handed_wakeups(&other).len(), 1);
}

/// A card that becomes ready while a slot is free can start at once,
/// so the hub must hear of it, or the card waits until a slot fills
/// and frees again.
#[test]
fn run_watch_wake_hands_newly_ready_card() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    set_active_cards(&mut test_tools, 2);

    // The first scan only saves what it saw.
    scan_for_wakeups(&test_tools);
    add_ready_card(&mut test_tools, "DEMO-KB-003");
    scan_for_wakeups(&test_tools);

    let freed = json!({
        "kind": "capacity_available",
        "active": 2,
        "limit": 3,
        "ready_todo": 1,
    });
    assert_eq!(read_handed_wakeups(&run), [freed]);
}

/// Each run numbers its hubs from 1, so an ended run can name the hub
/// a newer run has now. No `hub next` reads the ended run's log, so a
/// line appended there is lost.
#[test]
fn run_watch_wake_skips_ended_run() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    // The ended run named the same hub a day before the newer run.
    let ended = make_earlier_sorting_run(&test_tools, "kanban-hub-1", "2026-11-11T08:00:00Z");
    add_ready_card(&mut test_tools, "DEMO-KB-003");

    for active in [3, 2] {
        set_active_cards(&mut test_tools, active);
        scan_for_wakeups(&test_tools);
    }

    assert_eq!(read_handed_wakeups(&run).len(), 1);
    assert_eq!(read_handed_wakeups(&ended), [] as [Value; 0]);
}

/// Session names repeat, so a run started after a scan saw a request
/// can name its hub like the session that filed it. That hub never
/// waited on the request, so the line would send it after a merge it
/// knows nothing of.
#[test]
fn run_watch_wake_skips_run_started_later() {
    let mut test_tools = TestTools::new();
    make_watched_run(&mut test_tools);
    // The filer's pane is open, but no run names it yet.
    let filer = make_agent("kanban-hub-3", AgentStatus::Idle);
    test_tools.herdr.agents.push(filer);
    let start = Zoned::now();
    let minutes_later = |minutes| {
        start
            .checked_add(SignedDuration::from_mins(minutes))
            .unwrap()
    };
    save_request_state(&test_tools, "kanban-hub-3", "pending");
    scan_for_wakeups_at(&test_tools, &start);

    // A newer run names the filer as its hub after the first scan saw
    // the request, and a scan sees it still pending after that.
    let named_at = minutes_later(1).timestamp().to_string();
    let newer = make_earlier_sorting_run(&test_tools, "kanban-hub-3", &named_at);
    scan_for_wakeups_at(&test_tools, &minutes_later(2));
    save_request_state(&test_tools, "kanban-hub-3", "ran");
    scan_for_wakeups_at(&test_tools, &minutes_later(3));

    assert_eq!(read_handed_wakeups(&newer), [] as [Value; 0]);
}

/// With no hub running, no `hub next` reads a wakeup, so the scan must
/// not read the board, which takes over a minute on a large board.
#[test]
fn run_watch_wake_skips_board_without_hub() {
    let test_tools = TestTools::new();

    scan_for_wakeups(&test_tools);

    assert_eq!(test_tools.cards.list_calls.get(), 0);
}

/// One run whose log cannot be written must not cost the other runs
/// their wakeups. The scan still fails, so its log names the run.
#[test]
fn run_watch_wake_serves_others_despite_failure() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    let other_hub = make_agent("kanban-hub-2", AgentStatus::Idle);
    test_tools.herdr.agents.push(other_hub);
    let other = make_earlier_sorting_run(&test_tools, "kanban-hub-2", "2026-11-11T08:00:00Z");
    add_ready_card(&mut test_tools, "DEMO-KB-003");
    set_active_cards(&mut test_tools, 3);
    scan_for_wakeups(&test_tools);
    // The run that sorts first cannot be written, so it is served first.
    let read_only = fs::Permissions::from_mode(0o444);
    fs::set_permissions(other.path().join("events.jsonl"), read_only).unwrap();

    set_active_cards(&mut test_tools, 2);
    let tools = test_tools.tools();
    let scanned = run_watch_wake(&tools, test_tools.path(), &Zoned::now(), &mut Vec::new());

    assert!(scanned.is_err());
    assert_eq!(read_handed_wakeups(&run).len(), 1);
}

/// Holds the lock of `hub watch wake` as a running scan does.
fn hold_scan_lock(test_tools: &TestTools) -> File {
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    let lock = File::create(folder.join("wakeups.lock")).unwrap();
    lock.lock().unwrap();
    lock
}

/// Two scans that read `wakeups.json` before either writes it would
/// hand one change twice, such as a scan run by hand beside the
/// watch's. A scan that finds the lock held must hand nothing.
#[test]
fn run_watch_wake_hands_nothing_while_locked() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    save_pull_request_check(&test_tools, "FAILURE");
    let _lock = hold_scan_lock(&test_tools);

    let tools = test_tools.tools();
    let scanned = run_watch_wake(&tools, test_tools.path(), &Zoned::now(), &mut Vec::new());

    assert_eq!(scanned.unwrap().lines, ["a scan already runs"]);
    assert_eq!(read_handed_wakeups(&run), [] as [Value; 0]);
}

/// A scan saves its wakeups in `wakeups.json` before it hands any, or
/// a failed save would print each line again at the next scan. When
/// that file cannot be written, the scan must fail and hand nothing.
#[test]
fn watch_wake_hands_nothing_while_file_unwritable() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_ready_card(&mut test_tools, "DEMO-KB-003");
    set_active_cards(&mut test_tools, 3);
    scan_for_wakeups(&test_tools);
    // The lock file exists now, so only writing `wakeups.json` fails.
    let folder = test_tools.state_folder().join("hub");
    let read_only = fs::Permissions::from_mode(0o555);
    fs::set_permissions(&folder, read_only).unwrap();

    set_active_cards(&mut test_tools, 2);
    let tools = test_tools.tools();
    let scanned = run_watch_wake(&tools, test_tools.path(), &Zoned::now(), &mut Vec::new());
    let writable = fs::Permissions::from_mode(0o755);
    fs::set_permissions(&folder, writable).unwrap();

    assert!(scanned.is_err());
    assert_eq!(read_handed_wakeups(&run), [] as [Value; 0]);
}

/// The watch must start `hub watch wake` by itself, or no wakeup
/// reaches a hub.
#[test]
fn run_watch_starts_wake_scan() {
    let test_tools = TestTools::new();
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);
    let program = test_tools.write_script("hub", "", "", 0);
    let options = WatchOptions {
        program: program.clone(),
        ..make_options(&test_tools, &notifier, 1)
    };

    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();

    assert_eq!(wait_for_script_calls(&program), [["watch", "wake"]]);
}

/// Adds the working session `WORKER` in the worktree of a new card
/// repository, on the active card `WORKER_CARD`. No run has added the
/// session yet. Returns the main checkout, whose branch is the base
/// of the worktree's branch.
fn add_worker_in_worktree(test_tools: &mut TestTools) -> PathBuf {
    let main = make_card_repo(&test_tools.path().join("repo"));
    add_worker_in_folder(test_tools, main.with_file_name("card-wt"));
    main
}

/// Adds the working session `WORKER` in `folder`, on the active card
/// `WORKER_CARD`. No run has added the session yet.
fn add_worker_in_folder(test_tools: &mut TestTools, folder: PathBuf) {
    let worker = Agent {
        folders: vec![folder],
        ..make_agent(WORKER, AgentStatus::Working)
    };
    test_tools.herdr.agents.push(worker);
    let cards = &mut test_tools.cards;
    cards.stages.insert(WORKER_CARD.to_owned(), Stage::Active);
    let notes = &mut cards.card_notes;
    notes.insert(WORKER_CARD.to_owned(), CardNote::default());
}

/// Returns the `wakeups` list of `wakeups.json`, which holds each
/// handed wakeup and each rebase saved for a later hub.
fn read_saved_wakeups(test_tools: &TestTools) -> Vec<Value> {
    let path = test_tools.state_folder().join("hub/wakeups.json");
    let file: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    file["wakeups"].as_array().unwrap().clone()
}

/// A hub must hear once that a card's branch fell behind each new
/// commit of its base, or the branch drifts until it conflicts. A
/// branch still behind the same commit a minute later must not print
/// again, also after a read that gave the card no check. A text
/// conflict is handed too, also once the card is in review, since the
/// worker settles it in the rebase.
#[test]
fn run_watch_wake_hands_rebase_once() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    let main = add_worker_in_worktree(&mut test_tools);
    // The branch's own commit comes first, so every later change is
    // a new commit of the base alone.
    commit_file(&main.with_file_name("card-wt"), "notes.txt", "card\n");

    // Each scan is a new process that starts from the saved file. The
    // branch is up to date, then one commit behind for three scans.
    scan_for_wakeups(&test_tools);
    commit_file(&main, "one.txt", "base\n");
    scan_for_wakeups(&test_tools);
    // A blocked card gets no check, as while its worker waits to be
    // closed, so this read does not need the handed rebase.
    test_tools
        .cards
        .stages
        .insert(WORKER_CARD.to_owned(), Stage::Blocked);
    scan_for_wakeups(&test_tools);
    // The card then waits for review, where its branch is read too.
    test_tools
        .cards
        .stages
        .insert(WORKER_CARD.to_owned(), Stage::InReview);
    scan_for_wakeups(&test_tools);
    // The base then commits other text under the name the branch
    // added.
    commit_file(&main, "notes.txt", "base\n");
    scan_for_wakeups(&test_tools);

    let handed = read_handed_wakeups(&run);
    let states: Vec<&Value> = handed.iter().map(|wakeup| &wakeup["state"]).collect();
    let one_behind = json!({"clean_behind": {"commits": 1}});
    let text_conflict = json!({"text_conflict": {"files": ["notes.txt"]}});
    assert_eq!(states, [&one_behind, &text_conflict]);
    assert_ne!(handed[0]["base_commit"], handed[1]["base_commit"]);
}

/// A card can stay behind one base commit for more than a week, such
/// as while its pull request waits for review. Its handed rebase must
/// outlast the 7 days other handed entries are kept, also past one
/// later read that gives the card no check, or the hub hears of the
/// same commit twice.
#[test]
fn run_watch_wake_hands_old_rebase_once() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");
    let first_scan = Zoned::now();
    let eight_days_later = first_scan
        .checked_add(SignedDuration::from_hours(8 * 24))
        .unwrap();

    // The second late scan would hand the line again if the first had
    // cut the old entry. The card is blocked for the third, so that read
    // gives it no check.
    scan_for_wakeups_at(&test_tools, &first_scan);
    scan_for_wakeups_at(&test_tools, &eight_days_later);
    scan_for_wakeups_at(&test_tools, &eight_days_later);
    test_tools
        .cards
        .stages
        .insert(WORKER_CARD.to_owned(), Stage::Blocked);
    scan_for_wakeups_at(&test_tools, &eight_days_later);
    test_tools
        .cards
        .stages
        .insert(WORKER_CARD.to_owned(), Stage::Active);
    scan_for_wakeups_at(&test_tools, &eight_days_later);

    let handed = read_handed_wakeups(&run);
    let states: Vec<&Value> = handed.iter().map(|wakeup| &wakeup["state"]).collect();
    assert_eq!(states, [&json!({"clean_behind": {"commits": 1}})]);
}

/// Only the user can settle a binary file changed on both sides, so a
/// rebase line for it would send a worker into a rebase that cannot
/// finish. The card shows in `hub waiting` instead.
#[test]
fn run_watch_wake_skips_structural_conflict() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    let main = add_worker_in_worktree(&mut test_tools);

    // A branch that is only behind is handed, which shows the scan
    // reads this card.
    commit_file(&main, "one.txt", "base\n");
    scan_for_wakeups(&test_tools);
    // The base and the branch then each commit another binary file
    // under one name.
    commit_file(&main, "image.bin", "\0base");
    commit_file(&main.with_file_name("card-wt"), "image.bin", "\0card");
    scan_for_wakeups(&test_tools);

    let handed = read_handed_wakeups(&run);
    let states: Vec<&Value> = handed.iter().map(|wakeup| &wakeup["state"]).collect();
    assert_eq!(states, [&json!({"clean_behind": {"commits": 1}})]);
}

/// A rebase found while no run has the card's worker must reach the
/// hub that adds the worker later, or the branch stays behind with
/// nobody told. Until then the saved entry keeps the first time in
/// `no_hub_since`, which tells a reader of the file how long no hub
/// has heard of it, also past the 7 days other entries are kept.
#[test]
fn run_watch_wake_hands_unclaimed_rebase_later() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");
    let first_scan = Zoned::now();
    let eight_days_later = first_scan
        .checked_add(SignedDuration::from_hours(8 * 24))
        .unwrap();

    // The run's hub runs, but the run has not added the worker.
    scan_for_wakeups_at(&test_tools, &first_scan);
    let saved_first = read_saved_wakeups(&test_tools);
    scan_for_wakeups_at(&test_tools, &eight_days_later);
    let saved_without_hub = read_saved_wakeups(&test_tools);
    let handed_without_hub = read_handed_wakeups(&run);
    add_worker(run.path(), WORKER);
    scan_for_wakeups_at(&test_tools, &eight_days_later);

    assert_eq!(handed_without_hub, Vec::<Value>::new());
    assert_eq!(saved_without_hub.len(), 1, "{saved_without_hub:?}");
    let first_time = &saved_first[0]["no_hub_since"];
    assert!(first_time.is_string(), "{saved_first:?}");
    assert_eq!(&saved_without_hub[0]["no_hub_since"], first_time);
    let handed = read_handed_wakeups(&run);
    let states: Vec<&Value> = handed.iter().map(|wakeup| &wakeup["state"]).collect();
    assert_eq!(states, [&json!({"clean_behind": {"commits": 1}})]);
    let saved = read_saved_wakeups(&test_tools);
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0].get("no_hub_since"), None);
}

/// A rebase saved for a later hub must go once the branch no longer
/// needs it, such as after the worker merged the base in. No age cut
/// drops a rebase, so else the entry and its stale `no_hub_since` stay
/// in `wakeups.json` for good.
#[test]
fn run_watch_wake_drops_unneeded_unclaimed_rebase() {
    let mut test_tools = TestTools::new();
    make_watched_run(&mut test_tools);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");

    // The run's hub runs, but the run has not added the worker.
    scan_for_wakeups(&test_tools);
    let saved_while_behind = read_saved_wakeups(&test_tools);
    // The base's commit is taken back, so the branch is up to date.
    run_git(&main, &["reset", "--hard", "HEAD~1"]);
    scan_for_wakeups(&test_tools);
    let saved_up_to_date = read_saved_wakeups(&test_tools);

    assert_eq!(saved_while_behind.len(), 1, "{saved_while_behind:?}");
    assert_eq!(saved_up_to_date, Vec::<Value>::new());
}

/// A handed rebase must go 7 days after the last read that needed it,
/// such as after the worker rebased. No age cut drops a rebase, so else
/// `wakeups.json` keeps an entry for each old base commit for good.
#[test]
fn run_watch_wake_drops_old_unneeded_rebase() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");
    let first_scan = Zoned::now();
    let eight_days_later = first_scan
        .checked_add(SignedDuration::from_hours(8 * 24))
        .unwrap();

    // The rebase is handed, then the base's commit is taken back, so
    // the branch is up to date.
    scan_for_wakeups_at(&test_tools, &first_scan);
    let saved_while_behind = read_saved_wakeups(&test_tools);
    run_git(&main, &["reset", "--hard", "HEAD~1"]);
    scan_for_wakeups_at(&test_tools, &eight_days_later);
    let saved_a_week_later = read_saved_wakeups(&test_tools);

    assert_eq!(saved_while_behind.len(), 1, "{saved_while_behind:?}");
    assert_eq!(saved_a_week_later, Vec::<Value>::new());
}

/// A failed card list reads no card. The saved rebase must outlast
/// that scan, or the next scan that reads the card tells the hub of
/// the same base commit again.
#[test]
fn run_watch_wake_keeps_rebase_without_cards() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");
    let first_scan = Zoned::now();
    let eight_days_later = first_scan
        .checked_add(SignedDuration::from_hours(8 * 24))
        .unwrap();

    // Between the two late scans, only the first fails its card list.
    scan_for_wakeups_at(&test_tools, &first_scan);
    test_tools.cards.read_error = Some("card: no default vault".to_owned());
    scan_for_wakeups_at(&test_tools, &eight_days_later);
    test_tools.cards.read_error = None;
    scan_for_wakeups_at(&test_tools, &eight_days_later);

    let handed = read_handed_wakeups(&run);
    let states: Vec<&Value> = handed.iter().map(|wakeup| &wakeup["state"]).collect();
    assert_eq!(states, [&json!({"clean_behind": {"commits": 1}})]);
}

/// Only the run that owns the card's worker may tell it to rebase. A
/// line in another hub's run would send a worker that hub does not own
/// into a rebase.
#[test]
fn run_watch_wake_hands_rebase_to_owner() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    // Another open run sorts first and added the worker earlier.
    let other = add_run_with_older_claim(&mut test_tools);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");

    scan_for_wakeups(&test_tools);

    let handed = read_handed_wakeups(&run);
    assert_eq!(handed.len(), 1, "{handed:?}");
    assert_eq!(read_handed_wakeups(&other), [] as [Value; 0]);
}

/// A run whose log cannot be read may own the card's worker, so no
/// rebase is handed while it stays unread. The owner must still get
/// the line once the log reads again, and only once.
#[test]
fn run_watch_wake_holds_rebase_unread_log() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    let other = add_run_with_older_claim(&mut test_tools);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");
    let other_log = other.path().join("events.jsonl");

    // The other run's log is unreadable for one scan, then readable
    // for two.
    fs::set_permissions(&other_log, fs::Permissions::from_mode(0o000)).unwrap();
    scan_for_wakeups(&test_tools);
    let handed_while_unread = read_handed_wakeups(&run);
    fs::set_permissions(&other_log, fs::Permissions::from_mode(0o644)).unwrap();
    scan_for_wakeups(&test_tools);
    scan_for_wakeups(&test_tools);

    assert_eq!(handed_while_unread, [] as [Value; 0]);
    let handed = read_handed_wakeups(&run);
    let states: Vec<&Value> = handed.iter().map(|wakeup| &wakeup["state"]).collect();
    assert_eq!(states, [&json!({"clean_behind": {"commits": 1}})]);
}

/// A worker can start in the main checkout, in a worktree under the
/// main checkout, or in a subfolder of its worktree. Each must lead
/// to the card's worktree, or its branch is never checked and no hub
/// hears that it fell behind.
#[test]
fn run_watch_wake_finds_card_worktree() {
    // Each case adds a worktree on a branch at a path under `repo`,
    // and puts the worker's folder at the last path. Only a branch
    // that names the card leads there from the main checkout; others
    // carry a plan's key.
    let cases = [
        ("under-main", "feat/demo-90-rebase", "main/wt", "main/wt"),
        (
            "main-checkout",
            "feat/demo-kb-007-retries",
            "card-007",
            "main",
        ),
        (
            "subfolder",
            "feat/demo-90-rebase",
            "card-007",
            "card-007/hub",
        ),
    ];

    for (name, branch, worktree, worker_folder) in cases {
        let mut test_tools = TestTools::new();
        let run = make_watched_run(&mut test_tools);
        add_worker(run.path(), WORKER);
        let repo = test_tools.path().join("repo");
        let main = make_card_repo(&repo);
        let worktree = repo.join(worktree);
        let worktree = worktree.to_str().unwrap();
        run_git(&main, &["worktree", "add", "-b", branch, worktree]);
        let folder = repo.join(worker_folder);
        fs::create_dir_all(&folder).unwrap();
        add_worker_in_folder(&mut test_tools, folder);
        commit_file(&main, "one.txt", "base\n");

        scan_for_wakeups(&test_tools);

        let handed = read_handed_wakeups(&run);
        assert_eq!(handed.len(), 1, "{name}: {handed:?}");
    }
}

/// Returns the fault IDs and texts the last scan saved for the watch.
fn read_no_hub_faults(test_tools: &TestTools) -> Vec<(Value, Value)> {
    let path = test_tools.state_folder().join("hub/wake-faults.json");
    let file: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let faults = file["faults"].as_array().unwrap();
    let pairs = faults
        .iter()
        .map(|fault| (fault["id"].clone(), fault["text"].clone()));
    pairs.collect()
}

/// A failing pull request whose card's worker no live run claims must
/// show as a fault naming the card, or nobody fixes it. The fault must
/// end in the scan where a run adds the worker.
#[test]
fn run_watch_wake_faults_check_until_claimed() {
    let mut test_tools = TestTools::new();
    // The run's hub runs, but the run has not added the card's worker.
    let run = make_watched_run(&mut test_tools);
    let worker = make_agent(WORKER, AgentStatus::Working);
    test_tools.herdr.agents.push(worker);
    let stages = &mut test_tools.cards.stages;
    stages.insert(WORKER_CARD.to_owned(), Stage::Active);
    let note = CardNote {
        prs: vec!["https://github.com/demo/app/pull/2".to_owned()],
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert(WORKER_CARD.to_owned(), note);

    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);
    let without_worker = read_no_hub_faults(&test_tools);
    add_worker(run.path(), WORKER);
    scan_for_wakeups(&test_tools);

    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!("{WORKER_CARD} PR #2 fails, no hub to fix it")),
    );
    assert_eq!(without_worker, [expected]);
    assert_eq!(read_no_hub_faults(&test_tools), [] as [(Value, Value); 0]);
}

/// A rebase found while no open run has the card's worker must show
/// as a fault naming the card, or the branch drifts with nobody told.
/// The fault must end in the scan where a run adds the worker.
#[test]
fn run_watch_wake_faults_rebase_until_claimed() {
    let mut test_tools = TestTools::new();
    // The run's hub runs, but the run has not added the worker.
    let run = make_watched_run(&mut test_tools);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");

    scan_for_wakeups(&test_tools);
    let without_worker = read_no_hub_faults(&test_tools);
    add_worker(run.path(), WORKER);
    scan_for_wakeups(&test_tools);

    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!("{WORKER_CARD} needs a rebase, no hub to fix it")),
    );
    assert_eq!(without_worker, [expected]);
    assert_eq!(read_no_hub_faults(&test_tools), [] as [(Value, Value); 0]);
}

/// A failed card list finds no check, no rebase and no filer's card.
/// That scan must keep the last faults, or each one goes from the
/// board for a scan and comes back as a new fault.
#[test]
fn run_watch_wake_keeps_faults_without_cards() {
    let mut test_tools = TestTools::new();
    // The run's hub runs, but the run has not added the worker.
    make_watched_run(&mut test_tools);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");

    scan_for_wakeups(&test_tools);
    test_tools.cards.read_error = Some("card: no default vault".to_owned());
    scan_for_wakeups(&test_tools);

    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!("{WORKER_CARD} needs a rebase, no hub to fix it")),
    );
    assert_eq!(read_no_hub_faults(&test_tools), [expected]);
}

/// A finished request goes only to a run that had its filer when a
/// scan first saw it, so with none it must show as a fault naming the
/// filer's card. The fault must end once a run adds the filer later.
#[test]
fn run_watch_wake_faults_request_until_claimed() {
    let mut test_tools = TestTools::new();
    // The run's hub runs, but the run has not added the filer.
    let run = make_watched_run(&mut test_tools);
    let filer = make_agent(WORKER, AgentStatus::Working);
    test_tools.herdr.agents.push(filer);
    let stages = &mut test_tools.cards.stages;
    stages.insert(WORKER_CARD.to_owned(), Stage::Active);
    let notes = &mut test_tools.cards.card_notes;
    notes.insert(WORKER_CARD.to_owned(), CardNote::default());
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups(&test_tools);

    save_request_state(&test_tools, WORKER, "ran");
    scan_for_wakeups(&test_tools);
    let without_worker = read_no_hub_faults(&test_tools);
    // The run adds the filer after the scan that first saw the request.
    let later = Timestamp::now() + SignedDuration::from_mins(1);
    let added = json!({"at": later.to_string(), "event": "worker_added", "name": WORKER});
    append_event_line(run.path(), &added);
    scan_for_wakeups(&test_tools);

    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!(
            "{WORKER_CARD} request Aaa0001 ran, no hub to fix it"
        )),
    );
    assert_eq!(without_worker, [expected]);
    assert_eq!(read_no_hub_faults(&test_tools), [] as [(Value, Value); 0]);
}

/// A card in review with no session, such as one the user handles,
/// lost no hub. Its failing pull request must give no fault, or the
/// board shows a red row for each such card while a hub runs.
#[test]
fn run_watch_wake_ignores_check_without_worker() {
    let mut test_tools = TestTools::new();
    make_watched_run(&mut test_tools);
    let stages = &mut test_tools.cards.stages;
    stages.insert(WORKER_CARD.to_owned(), Stage::InReview);
    let note = CardNote {
        prs: vec!["https://github.com/demo/app/pull/2".to_owned()],
        ..CardNote::default()
    };
    let notes = &mut test_tools.cards.card_notes;
    notes.insert(WORKER_CARD.to_owned(), note);

    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);

    assert_eq!(read_no_hub_faults(&test_tools), [] as [(Value, Value); 0]);
}

/// Adds the working session `WORKER`, which no open run has, on the
/// active card `WORKER_CARD`. The card links pull request 2 of
/// demo/app, which fails.
fn add_failing_worker_without_hub(test_tools: &mut TestTools) {
    let worker = make_agent(WORKER, AgentStatus::Working);
    test_tools.herdr.agents.push(worker);
    let stages = &mut test_tools.cards.stages;
    stages.insert(WORKER_CARD.to_owned(), Stage::Active);
    let note = CardNote {
        prs: vec!["https://github.com/demo/app/pull/2".to_owned()],
        ..CardNote::default()
    };
    let notes = &mut test_tools.cards.card_notes;
    notes.insert(WORKER_CARD.to_owned(), note);
    save_pull_request_check(test_tools, "FAILURE");
}

/// On a PC with one hub, no hub runs once it ends, which is when a
/// card's failing pull request most needs a sign. The scan must still
/// show the fault.
#[test]
fn run_watch_wake_faults_check_without_hub() {
    let mut test_tools = TestTools::new();
    add_failing_worker_without_hub(&mut test_tools);

    scan_for_wakeups(&test_tools);

    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!("{WORKER_CARD} PR #2 fails, no hub to fix it")),
    );
    assert_eq!(read_no_hub_faults(&test_tools), [expected]);
}

/// With no hub running, a card's branch that fell behind its base has
/// nobody to rebase it. The scan must show the fault, or the branch
/// drifts until it conflicts.
#[test]
fn run_watch_wake_faults_rebase_without_hub() {
    let mut test_tools = TestTools::new();
    let main = add_worker_in_worktree(&mut test_tools);
    // A scan with no hub takes the stage from the card it reads.
    let note = test_tools.cards.card_notes.get_mut(WORKER_CARD).unwrap();
    note.stage = Some(Stage::Active);
    commit_file(&main, "one.txt", "base\n");

    scan_for_wakeups(&test_tools);

    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!("{WORKER_CARD} needs a rebase, no hub to fix it")),
    );
    assert_eq!(read_no_hub_faults(&test_tools), [expected]);
}

/// A run whose hub ended still owns its workers, but no `hub next`
/// reads its log. While another run's hub runs, a failing pull request
/// of such a worker must still show as a fault, or nobody fixes it.
#[test]
fn run_watch_wake_faults_ended_run_check() {
    let mut test_tools = TestTools::new();
    make_watched_run(&mut test_tools);
    // Herdr lists no `kanban-hub-2`, so this run's hub has ended.
    let ended = make_earlier_sorting_run(&test_tools, "kanban-hub-2", "2026-11-11T08:00:00Z");
    add_worker(ended.path(), WORKER);
    add_failing_worker_without_hub(&mut test_tools);

    scan_for_wakeups(&test_tools);

    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!("{WORKER_CARD} PR #2 fails, no hub to fix it")),
    );
    assert_eq!(read_no_hub_faults(&test_tools), [expected]);
}

/// Adds the open run `herdr-hub.a-first` of `kanban-hub-2`, which has
/// added no worker.
fn add_second_open_run(test_tools: &mut TestTools) {
    make_earlier_sorting_run(test_tools, "kanban-hub-2", "2026-11-11T08:00:00Z");
    let hub = make_agent("kanban-hub-2", AgentStatus::Idle);
    test_tools.herdr.agents.push(hub);
}

/// A check is handed once, so after the hub it went to ends, no hub
/// hears of it again. While another hub runs, it must show as a fault,
/// or it shows only once every hub has ended.
#[test]
fn run_watch_wake_faults_check_after_hub_ended() {
    let mut test_tools = TestTools::new();
    let run = make_run_with_card_worker(&mut test_tools);
    add_second_open_run(&mut test_tools);
    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);

    remove_first_hub(&mut test_tools);
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_failed_check_wakeup()]);
    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!("{WORKER_CARD} PR #2 fails, no hub to fix it")),
    );
    assert_eq!(read_no_hub_faults(&test_tools), [expected]);
}

/// A rebase is handed once for each base commit, so after the hub it
/// went to ends, no hub hears of it again. While another hub runs, it
/// must show as a fault, or the branch drifts with nobody told.
#[test]
fn run_watch_wake_faults_rebase_after_hub_ended() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    add_second_open_run(&mut test_tools);
    let main = add_worker_in_worktree(&mut test_tools);
    commit_file(&main, "one.txt", "base\n");
    scan_for_wakeups(&test_tools);

    remove_first_hub(&mut test_tools);
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run).len(), 1);
    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!("{WORKER_CARD} needs a rebase, no hub to fix it")),
    );
    assert_eq!(read_no_hub_faults(&test_tools), [expected]);
}

/// Two cards can link one pull request, and its check is handed once.
/// While a run reads it for one card, a hub is on it, so the other
/// card's worker in no run must give no fault, in this scan or later.
#[test]
fn run_watch_wake_skips_fault_for_shared_check() {
    let mut test_tools = TestTools::new();
    make_run_with_card_worker(&mut test_tools);
    // This card sorts first, links the pull request, and its worker is
    // in no run.
    let other = make_agent("demo-kb-001-impl", AgentStatus::Working);
    test_tools.herdr.agents.push(other);
    let stages = &mut test_tools.cards.stages;
    stages.insert("DEMO-KB-001".to_owned(), Stage::Active);
    let note = CardNote {
        project: "Demo".to_owned(),
        prs: vec!["https://github.com/demo/app/pull/2".to_owned()],
        ..CardNote::default()
    };
    let notes = &mut test_tools.cards.card_notes;
    notes.insert("DEMO-KB-001".to_owned(), note);

    save_pull_request_check(&test_tools, "FAILURE");
    scan_for_wakeups(&test_tools);
    let first_scan = read_no_hub_faults(&test_tools);
    scan_for_wakeups(&test_tools);

    assert_eq!(first_scan, [] as [(Value, Value); 0]);
    assert_eq!(read_no_hub_faults(&test_tools), [] as [(Value, Value); 0]);
}

/// A finished request whose filer's hub ended has nobody to act on it.
/// With no hub running, the scan must still show it as a fault naming
/// the filer's card, from the request a scan with a hub saved.
#[test]
fn run_watch_wake_faults_request_without_hub() {
    let mut test_tools = TestTools::new();
    make_watched_run(&mut test_tools);
    let filer = make_agent(WORKER, AgentStatus::Working);
    test_tools.herdr.agents.push(filer);
    let stages = &mut test_tools.cards.stages;
    stages.insert(WORKER_CARD.to_owned(), Stage::Active);
    let notes = &mut test_tools.cards.card_notes;
    notes.insert(WORKER_CARD.to_owned(), CardNote::default());
    save_request_state(&test_tools, WORKER, "pending");
    scan_for_wakeups(&test_tools);

    // The run's hub ends, and the request finishes.
    remove_first_hub(&mut test_tools);
    save_request_state(&test_tools, WORKER, "ran");
    scan_for_wakeups(&test_tools);

    let expected = (
        json!(format!("fault:no-hub:{WORKER_CARD}")),
        json!(format!(
            "{WORKER_CARD} request Aaa0001 ran, no hub to fix it"
        )),
    );
    assert_eq!(read_no_hub_faults(&test_tools), [expected]);
}

/// A scan with no hub hands the failing check to no run. A hub that
/// starts later and adds the worker must still be handed it, or it
/// never hears of the failing pull request.
#[test]
fn run_watch_wake_later_hub_gets_check() {
    let mut test_tools = TestTools::new();
    add_failing_worker_without_hub(&mut test_tools);

    scan_for_wakeups(&test_tools);
    // A hub starts and adds the worker after the scan with no hub.
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    scan_for_wakeups(&test_tools);

    assert_eq!(read_handed_wakeups(&run), [make_failed_check_wakeup()]);
}

/// The board reads a missing `faults.json` as a stopped watcher. A
/// watch that never writes it shows `hub watcher stopped` while a hub
/// runs, and no fault it finds reaches the user.
#[test]
fn run_watch_writes_faults_file_for_board() {
    let mut test_tools = TestTools::new();
    make_watched_run(&mut test_tools);
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);

    let options = make_options(&test_tools, &notifier, 1);
    run_watch(&test_tools.tools(), &options, &mut Vec::new()).unwrap();

    let path = test_tools.state_folder().join("hub/faults.json");
    let file: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(file["faults"], json!([]));
}
