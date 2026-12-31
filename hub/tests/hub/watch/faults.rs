//! Tests of the faults the watcher finds, in `src/watch/faults.rs`.

use std::fs::{self, File};
use std::time::SystemTime;

use hub::external::herdr::AgentStatus;
use hub::shared::run_folder::RunFolder;
use hub::watch::faults::{SavedFault, find_faults, save_found_faults};
use jiff::{SignedDuration, Zoned};
use serde_json::{Value, json};

use super::{NOW, add_worker, append_event_line, make_watched_run};
use crate::common::{TestTools, make_agent};

/// Runs `find_faults` as the watcher would `minutes` from now, so a
/// report the test just wrote is that old.
fn find_faults_after(test_tools: &TestTools, minutes: i64) -> Vec<SavedFault> {
    let now = Zoned::now()
        .checked_add(SignedDuration::from_mins(minutes))
        .unwrap();
    let mut failures = Vec::new();
    let faults = find_faults(&test_tools.tools(), test_tools.path(), &now, &mut failures).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    faults
}

/// An unread report of `worker` in the run folder.
fn write_report(run: &RunFolder, worker: &str) {
    fs::write(run.path().join(format!("report-{worker}.md")), "done\n").unwrap();
}

/// The run's lock as a waiting `hub next` holds it, until the
/// returned file closes.
fn hold_next_lock(run: &RunFolder) -> File {
    let lock = File::create(run.path().join(".watcher.lock")).unwrap();
    lock.lock().unwrap();
    lock
}

/// The event `hub next` writes when it announces `worker`'s report.
fn record_announced_report(run: &RunFolder, worker: &str) {
    let report = run.path().join(format!("report-{worker}.md"));
    let modified = fs::metadata(&report).unwrap().modified().unwrap();
    let mtime_ns = modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let announced = json!({"at": "2026-11-12T08:12:00Z", "event": "announced",
        "name": worker, "mtime_ns": u64::try_from(mtime_ns).unwrap()});
    append_event_line(run.path(), &announced);
}

/// A hub that sits idle while reports wait gives no other sign, and
/// its workers stall for hours. The fault must name the hub and count
/// every unread report, so the user knows which tab to open.
#[test]
fn find_faults_names_hub_not_listening() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    write_report(&run, "demo-kb-007-impl");
    write_report(&run, "demo-kb-008-impl");

    let faults = find_faults_after(&test_tools, 11);

    assert_eq!(faults.len(), 1, "{faults:?}");
    let fault = &faults[0];
    assert_eq!(fault.id, "fault:not-listening:kanban-hub-1");
    assert_eq!(
        fault.text,
        "kanban-hub-1 is not listening, 2 reports unread"
    );
    assert_eq!(fault.session.as_deref(), Some("kanban-hub-1"));
}

/// A hub in a long turn or of unknown state may still be listening,
/// and so is one whose `hub next` waits or already announced the
/// report. A hub often reads a report a few minutes after it lands. A
/// fault for any would teach the user to ignore the one that matters.
#[test]
fn find_faults_skips_hub_that_may_listen() {
    let cases = [
        ("hub in a long turn", AgentStatus::Working, false, false, 11),
        ("hub next waits", AgentStatus::Idle, true, false, 11),
        ("hub state unknown", AgentStatus::Unknown, false, false, 11),
        ("hub next announced it", AgentStatus::Idle, false, true, 11),
        ("report too new", AgentStatus::Idle, false, false, 9),
    ];
    for (name, hub_status, next_waits, was_announced, minutes) in cases {
        let mut test_tools = TestTools::new();
        let run = make_watched_run(&mut test_tools);
        test_tools.herdr.agents.last_mut().unwrap().status = hub_status;
        write_report(&run, "demo-kb-007-impl");
        if was_announced {
            record_announced_report(&run, "demo-kb-007-impl");
        }
        let _next_lock = next_waits.then(|| hold_next_lock(&run));

        let faults = find_faults_after(&test_tools, minutes);

        assert!(faults.is_empty(), "{name}: {faults:?}");
    }
}

/// Each run numbers its hubs from 1, so an ended run can name the hub
/// that a newer run has now. The ended run's old reports must not
/// raise a fault against that hub every minute it sits idle.
#[test]
fn find_faults_skips_hub_of_newer_run() {
    let mut test_tools = TestTools::new();
    make_watched_run(&mut test_tools);
    // An older run that named `kanban-hub-1` too, with a report unread.
    let old_run = test_tools.path().join("herdr-hub.old");
    fs::create_dir(&old_run).unwrap();
    let started =
        json!({"at": "2026-11-12T07:00:00Z", "event": "watch_started", "hub": "kanban-hub-1"});
    append_event_line(&old_run, &started);
    write_report(&RunFolder::open(&old_run).unwrap(), "demo-kb-007-impl");

    let faults = find_faults_after(&test_tools, 11);

    assert!(faults.is_empty(), "{faults:?}");
}

/// Each machine numbers its own hubs, so another machine's idle hub
/// can carry the name of a local run's hub. That hub reads only its
/// own machine's runs, so a fault against it every minute is false.
#[test]
fn find_faults_skips_other_machines_hub() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    test_tools.herdr.agents.last_mut().unwrap().machine = Some("other-pc".to_owned());
    write_report(&run, "demo-kb-007-impl");

    let faults = find_faults_after(&test_tools, 11);

    assert!(faults.is_empty(), "{faults:?}");
}

/// Tabs that a run left open when its hub ended pile up with no other
/// sign. The fault must count only those tabs, and a tab of two such
/// sessions once. Counting a live hub's workers would keep it from ever
/// clearing, and so would a tab that `hub clean --orphans` keeps since
/// a live worker shares it.
#[test]
fn find_faults_counts_tabs_of_ended_runs() {
    let mut test_tools = TestTools::new();
    let live_run = make_watched_run(&mut test_tools);
    add_worker(live_run.path(), "demo-kb-007-impl");
    // The run of `kanban-hub-2`, a hub Herdr no longer lists.
    let ended_run = test_tools.path().join("herdr-hub.ended");
    fs::create_dir(&ended_run).unwrap();
    let started =
        json!({"at": "2026-11-12T07:00:00Z", "event": "watch_started", "hub": "kanban-hub-2"});
    append_event_line(&ended_run, &started);
    add_worker(&ended_run, "demo-kb-008-impl");
    add_worker(&ended_run, "demo-kb-009-impl");
    add_worker(&ended_run, "demo-kb-010-impl");
    for worker in ["demo-kb-007-impl", "demo-kb-008-impl", "demo-kb-009-impl"] {
        let agent = make_agent(worker, AgentStatus::Idle);
        test_tools.herdr.agents.push(agent);
    }
    // The ended run's two workers share one tab.
    let shared_tab = make_agent("demo-kb-008-impl", AgentStatus::Idle).tab_id;
    test_tools.herdr.agents.last_mut().unwrap().tab_id = shared_tab;
    // An ended run's worker in the live worker's tab.
    let mut kept_worker = make_agent("demo-kb-010-impl", AgentStatus::Idle);
    kept_worker.tab_id = make_agent("demo-kb-007-impl", AgentStatus::Idle).tab_id;
    test_tools.herdr.agents.push(kept_worker);

    let faults = find_faults_after(&test_tools, 0);

    assert_eq!(faults.len(), 1, "{faults:?}");
    let fault = &faults[0];
    assert_eq!(fault.id, "fault:orphans");
    assert_eq!(fault.text, "1 tab belongs to no live hub");
    assert_eq!(fault.session, None);
}

/// The wake scan's file as a scan at `NOW` writes it, with one
/// `fault:no-hub:DEMO-KB-007`.
fn write_wake_faults(test_tools: &TestTools) {
    let fault = json!({
        "id": "fault:no-hub:DEMO-KB-007",
        "text": "DEMO-KB-007 PR #2 fails, no hub to fix it",
        "session": null,
    });
    let file = json!({"written_at": "2026-12-13T14:30:00Z", "faults": [fault]});
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("wake-faults.json"), file.to_string()).unwrap();
}

/// Returns the IDs in the `faults.json` that the board reads.
fn read_saved_fault_ids(test_tools: &TestTools) -> Vec<String> {
    let path = test_tools.state_folder().join("hub/faults.json");
    let file: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let faults = file["faults"].as_array().unwrap();
    let ids = faults
        .iter()
        .map(|fault| fault["id"].as_str().unwrap().to_owned());
    ids.collect()
}

/// Only the wake scan finds a card with no hub, in its own process, so
/// the pass must carry its faults to the board. A file the scan
/// stopped writing must not keep an old fault on the board.
#[test]
fn save_found_faults_ages_out_wake_faults() {
    let cases = [
        ("scan 14 minutes ago", 14, vec!["fault:no-hub:DEMO-KB-007"]),
        ("scan 16 minutes ago", 16, vec![]),
    ];
    for (name, minutes, expected) in cases {
        let test_tools = TestTools::new();
        write_wake_faults(&test_tools);
        let now = NOW.parse::<Zoned>().unwrap();
        let now = now.checked_add(SignedDuration::from_mins(minutes)).unwrap();

        let failures = save_found_faults(&test_tools.tools(), test_tools.path(), &now).unwrap();

        assert!(failures.is_empty(), "{name}: {failures:?}");
        assert_eq!(read_saved_fault_ids(&test_tools), expected, "{name}");
    }
}

/// The board reads only `faults.json`, so the pass must save the
/// watcher's own faults beside the wake scan's. Saving only the scan's
/// would hide every not-listening and orphans fault while a card has
/// no hub.
#[test]
fn save_found_faults_also_saves_own_faults() {
    let mut test_tools = TestTools::new();
    // An open worker of the run of `kanban-hub-2`, a hub Herdr no
    // longer lists, gives the watcher's own `fault:orphans`.
    let ended_run = test_tools.path().join("herdr-hub.ended");
    fs::create_dir(&ended_run).unwrap();
    let started =
        json!({"at": "2026-11-12T07:00:00Z", "event": "watch_started", "hub": "kanban-hub-2"});
    append_event_line(&ended_run, &started);
    add_worker(&ended_run, "demo-kb-008-impl");
    let agent = make_agent("demo-kb-008-impl", AgentStatus::Idle);
    test_tools.herdr.agents.push(agent);
    write_wake_faults(&test_tools);
    let now = NOW.parse::<Zoned>().unwrap();

    let failures = save_found_faults(&test_tools.tools(), test_tools.path(), &now).unwrap();

    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(
        read_saved_fault_ids(&test_tools),
        ["fault:orphans", "fault:no-hub:DEMO-KB-007"]
    );
}
