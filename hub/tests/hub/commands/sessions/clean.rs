//! Tests of `hub clean`.

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;

use hub::external::cards::{CardNote, Stage};
use hub::external::herdr::{Agent, AgentStatus, HerdrError, Pane, Workspace};
use hub::sessions::closing::{run_clean, run_clean_open_runs, run_clean_orphans};
use hub::shared::{HubError, Outcome};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use crate::commands::sessions::{read_notes, read_parked_record};
use crate::commands::{make_invocation, run_hub};
use crate::common::{TestTools, make_agent, make_time, read_events};
use crate::sessions::add_finished_worker;
use crate::watch::append_event_line;

/// `--open-runs` cleans every open run on this machine, so it must not
/// need one run folder. Looking for one first fails on a machine with
/// no hub running.
#[test]
fn clean_open_runs_needs_no_run_folder() {
    let test_tools = TestTools::new();

    let lines = run_hub(
        &make_invocation(&test_tools),
        &["clean", "--open-runs", "--dry-run"],
    );

    assert!(lines.is_ok(), "{lines:?}");
}

/// `hub clean --dry-run` only names what a clean would do. A dry run
/// that reached the clean as a real one would close the user's tabs.
#[test]
fn clean_dry_run_closes_no_tab() {
    let mut test_tools = TestTools::new();
    let folder = test_tools.path().to_owned();
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_demo-kb-001-impl".to_owned()),
        folders: vec![folder],
        ..make_agent("demo-kb-001-impl", AgentStatus::Idle)
    });
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Done);
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-001".to_owned(), CardNote::default());
    let run = test_tools.run_path();
    fs::write(
        run.join("report-demo-kb-001-impl.2214.read"),
        "PR opened.\n",
    )
    .unwrap();
    let args = ["clean", "--dry-run", "--run", run.to_str().unwrap()];

    let lines = run_hub(&make_invocation(&test_tools), &args).unwrap();

    assert_eq!(lines, ["would close demo-kb-001-impl: DEMO-KB-001 done"]);
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// Runs `run_clean`, as a dry run when `dry_run` is set, at `22:14`.
fn clean(test_tools: &TestTools, dry_run: bool) -> Outcome {
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_clean(&test_tools.tools(), &test_tools.run(), dry_run, &now).unwrap()
}

/// A finished session on a card whose work is over loses its tab,
/// and the line says which and why. A close with no line, or a line
/// with no close, tells the user the wrong thing. `notes.md` and the
/// event log are the only record of what the hub closed on its own.
#[test]
fn run_clean_closes_tab_and_says_why() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );

    let outcome = clean(&test_tools, false);

    assert_eq!(outcome.lines, ["closed demo-kb-001-impl: DEMO-KB-001 done"]);
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-001-impl"]
    );
    assert!(
        read_notes(&test_tools.run_path())
            .contains("- 2214 closed demo-kb-001-impl (DEMO-KB-001 done)\n")
    );
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.last().unwrap()["event"], "closed");
    assert_eq!(events.last().unwrap()["tab"], "w1:t-demo-kb-001-impl");
}

/// The user reads a dry run of `run_clean` on real tabs before the
/// first real run, so it must close, park, link and write nothing while it
/// names what it would do.
#[test]
fn run_clean_dry_run_changes_nothing() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );

    let outcome = clean(&test_tools, true);

    assert_eq!(
        outcome.lines,
        [
            "would close demo-kb-001-impl: DEMO-KB-001 done",
            "would park demo-kb-007-impl: DEMO-KB-007 in-review",
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
    assert!(test_tools.cards.links.borrow().is_empty());
    assert!(test_tools.cards.notes.borrow().is_empty());
    assert_eq!(read_parked_record(&test_tools, "demo-kb-007-impl"), None);
    assert!(read_events(&test_tools.run_path()).is_empty());
}

/// Every hub on the machine sees every Herdr agent, so `run_clean`
/// must never touch a tab with none of its run's sessions. Closing
/// another hub's finished worker, such as an auto run's, ends a session
/// that hub still tracks, and the user loses its tab with no word from
/// its hub.
#[test]
fn run_clean_leaves_other_runs_workers_open() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-002-auto",
        "DEMO-KB-002",
        Stage::Done,
    );
    // The second worker reported to another hub's run folder.
    let other_run = test_tools.path().join("other-run");
    fs::create_dir(&other_run).unwrap();
    let archive = "report-demo-kb-002-auto.2214.read";
    fs::rename(test_tools.run_path().join(archive), other_run.join(archive)).unwrap();

    let outcome = clean(&test_tools, false);

    assert_eq!(outcome.lines, ["closed demo-kb-001-impl: DEMO-KB-001 done"]);
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-001-impl"]
    );
}

/// Makes the run folder `herdr-hub.WORD` with HUB named in its log, as
/// `hub watch start` names it, and moves NAME's read report into it.
fn make_hub_run(test_tools: &TestTools, word: &str, hub: &str, name: &str) -> PathBuf {
    let run = test_tools.path().join(format!("herdr-hub.{word}"));
    fs::create_dir(&run).unwrap();
    let started = json!({"at": "2026-11-11T08:00:00Z", "event": "watch_started", "hub": hub});
    fs::write(run.join("events.jsonl"), format!("{started}\n")).unwrap();
    let archive = format!("report-{name}.2214.read");
    fs::rename(test_tools.run_path().join(&archive), run.join(archive)).unwrap();
    run
}

/// The clean job cleans only runs whose hub is open, so a run whose
/// hub ended keeps its finished tabs for the user to look at. A run
/// left out would keep its finished tabs forever.
#[test]
fn run_clean_open_runs_skips_ended_hubs() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-002-impl",
        "DEMO-KB-002",
        Stage::Done,
    );
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-1", AgentStatus::Idle));
    let open_run = make_hub_run(&test_tools, "open", "kanban-hub-1", "demo-kb-001-impl");
    make_hub_run(&test_tools, "ended", "kanban-hub-2", "demo-kb-002-impl");
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_open_runs(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        outcome.lines,
        [
            format!("{}:", open_run.display()),
            "  closed demo-kb-001-impl: DEMO-KB-001 done".to_owned(),
        ]
    );
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-001-impl"]
    );
}

/// Makes two finished workers on done cards and returns the folder of
/// the ended run. `demo-kb-001-impl` reported to the run of the open
/// hub `kanban-hub-1`, and `demo-kb-002-impl` to a run whose hub
/// `kanban-hub-2` ended.
fn make_open_and_ended_runs(test_tools: &mut TestTools) -> PathBuf {
    add_finished_worker(test_tools, "demo-kb-001-impl", "DEMO-KB-001", Stage::Done);
    add_finished_worker(test_tools, "demo-kb-002-impl", "DEMO-KB-002", Stage::Done);
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-1", AgentStatus::Idle));
    make_hub_run(test_tools, "open", "kanban-hub-1", "demo-kb-001-impl");
    make_hub_run(test_tools, "ended", "kanban-hub-2", "demo-kb-002-impl")
}

/// Writes `session-waits.json` with one flag on `session` that the
/// user has not answered. The session's pane carries no mark.
fn write_saved_wait(test_tools: &TestTools, session: &str) {
    let wait = json!({
        "id": format!("flag:{session}"),
        "kind": "flag",
        "session": session,
        "pane_id": format!("w1:p-{session}"),
        "text": "read the review",
        "asked_at": "2026-11-11T18:00:00Z",
        "by": "kanban-hub-2",
        "run": null,
        "gone": false,
    });
    let file = json!({"migrated": true, "next_id": 1, "waits": [wait]});
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("session-waits.json"), file.to_string()).unwrap();
}

/// `--orphans` closes the finished tabs of a run whose hub ended, which
/// no other clean reaches.
#[test]
fn run_clean_orphans_closes_ended_runs_tabs() {
    let mut test_tools = TestTools::new();
    let ended_run = make_open_and_ended_runs(&mut test_tools);
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_orphans(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        outcome.lines,
        [
            format!("{}:", ended_run.display()),
            "  closed demo-kb-002-impl: DEMO-KB-002 done".to_owned(),
        ]
    );
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-002-impl"]
    );
}

/// A session that a run with an open hub also names must stay, or a
/// hub that moved to a new run folder would lose its workers' tabs.
#[test]
fn run_clean_orphans_keeps_live_run_sessions() {
    let mut test_tools = TestTools::new();
    let ended_run = make_open_and_ended_runs(&mut test_tools);
    // The open hub's worker reported to the ended run too, as after its
    // hub moved to a new run folder.
    let archive = "report-demo-kb-001-impl.2214.read";
    let open_run = test_tools.path().join("herdr-hub.open");
    fs::copy(open_run.join(archive), ended_run.join(archive)).unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    run_clean_orphans(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-002-impl"]
    );
}

/// A `session-waits.json` that cannot be read may hold a wait of any
/// session, so `--orphans` must stop before it closes a tab.
#[test]
fn run_clean_orphans_fails_on_damaged_waits() {
    let mut test_tools = TestTools::new();
    make_open_and_ended_runs(&mut test_tools);
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("session-waits.json"), "{").unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let result = run_clean_orphans(&test_tools.tools(), false, &now);

    assert!(matches!(result, Err(HubError::File { .. })), "{result:?}");
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A `session-waits.json` that cannot be read may hold a wait of any
/// session, so a plain clean must keep every session until it is
/// fixed. Closing one would leave the user a wait with no session.
#[test]
fn run_clean_keeps_sessions_when_waits_damaged() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("session-waits.json"), "{").unwrap();

    let outcome = clean(&test_tools, false);

    assert_eq!(outcome.lines, ["nothing to close"]);
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A session with a saved flag or question stays until the user
/// answers it, even when its pane shows no mark. A closed tab would
/// leave the user a wait with no session to answer.
#[test]
fn run_clean_orphans_keeps_saved_wait_session() {
    let mut test_tools = TestTools::new();
    let ended_run = make_open_and_ended_runs(&mut test_tools);
    write_saved_wait(&test_tools, "demo-kb-002-impl");
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_orphans(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        outcome.lines,
        [
            format!("{}:", ended_run.display()),
            "  nothing to close".to_owned(),
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// `hub watch start` may give a hub any name, not only `<word>-hub-N`,
/// and an ended run can hold that hub's report. `--orphans` must keep
/// its tab, or it would close the hub of a live run.
#[test]
fn run_clean_orphans_keeps_hub_any_name() {
    let mut test_tools = TestTools::new();
    let ended_run = make_open_and_ended_runs(&mut test_tools);
    // The live run's hub `desk` has a plain name, and the ended run
    // holds its read report.
    let folder = test_tools.path().to_owned();
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_desk".to_owned()),
        folders: vec![folder],
        ..make_agent("desk", AgentStatus::Idle)
    });
    let desk_run = test_tools.path().join("herdr-hub.desk");
    fs::create_dir(&desk_run).unwrap();
    let started = json!({"at": "2026-11-11T08:00:00Z", "event": "watch_started", "hub": "desk"});
    fs::write(desk_run.join("events.jsonl"), format!("{started}\n")).unwrap();
    fs::write(ended_run.join("report-desk.2214.read"), "PR opened.\n").unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    run_clean_orphans(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-002-impl"]
    );
}

/// The dry run is how the user reads the list before any tab closes,
/// so it must name the tab the real run would close and close none.
#[test]
fn clean_orphans_dry_run_lists_without_closing() {
    let mut test_tools = TestTools::new();
    let ended_run = make_open_and_ended_runs(&mut test_tools);

    let lines = run_hub(
        &make_invocation(&test_tools),
        &["clean", "--orphans", "--dry-run"],
    )
    .unwrap();

    assert_eq!(
        lines,
        [
            format!("{}:", ended_run.display()),
            "  would close demo-kb-002-impl: DEMO-KB-002 done".to_owned(),
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A run whose log cannot be read, or a live run whose sessions cannot
/// be read, may name any open session, even a live hub's worker. So
/// `--orphans` must close no tab and say which folder stopped it.
#[test]
fn run_clean_orphans_closes_nothing_if_unreadable() {
    // A folder in place of a file fails every read of it.
    let cases = [
        ("unreadable run log", "herdr-hub.broken", "events.jsonl"),
        ("unreadable live run", "herdr-hub.open", "notes.md"),
    ];
    for (case, run_name, file) in cases {
        let mut test_tools = TestTools::new();
        make_open_and_ended_runs(&mut test_tools);
        let broken_run = test_tools.path().join(run_name);
        fs::create_dir_all(broken_run.join(file)).unwrap();
        let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

        let result = run_clean_orphans(&test_tools.tools(), false, &now);

        let text = match result {
            Err(HubError::NotDone(text)) => text,
            other => panic!("{case}: {other:?}"),
        };
        let skipped = format!("skipped {}: ", broken_run.display());
        let closed_nothing = "closed nothing, since a run that cannot be read may name any session";
        assert!(text.starts_with(&skipped), "{case}: {text}");
        assert!(text.ends_with(closed_nothing), "{case}: {text}");
        assert!(test_tools.herdr.closed_tabs.borrow().is_empty(), "{case}");
    }
}

/// An auto hub may still hand work to an ended run's sessions until it
/// sends its end brief, so `--orphans` must leave that run alone and
/// say why.
#[test]
fn run_clean_orphans_skips_unfinished_auto_run() {
    let mut test_tools = TestTools::new();
    let ended_run = make_open_and_ended_runs(&mut test_tools);
    fs::write(ended_run.join("approved.md"), "# Auto run 22\n").unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_orphans(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        outcome.lines,
        [format!(
            "skipped {}: auto run under way",
            ended_run.display()
        )]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// Several ended runs can add one session, as when a newer hub took
/// over its card. The session belongs to the run that added it last,
/// so its tab stays while that run's auto run is under way. Judged by
/// an older run, it would close.
#[test]
fn run_clean_orphans_follows_latest_adding_run() {
    let mut test_tools = TestTools::new();
    let ended_run = make_open_and_ended_runs(&mut test_tools);
    let worker = "demo-kb-002-impl";
    let added = json!({"at": "2026-11-11T09:00:00Z", "event": "worker_added", "name": worker});
    append_event_line(&ended_run, &added);
    // `herdr-hub.auto` comes before `herdr-hub.ended` in folder order,
    // so a rule that lets the last folder win gives the session to the
    // older run.
    let auto_run = test_tools.path().join("herdr-hub.auto");
    fs::create_dir(&auto_run).unwrap();
    let started =
        json!({"at": "2026-11-11T08:00:00Z", "event": "watch_started", "hub": "kanban-hub-3"});
    append_event_line(&auto_run, &started);
    let added = json!({"at": "2026-11-11T10:00:00Z", "event": "worker_added", "name": worker});
    append_event_line(&auto_run, &added);
    fs::write(auto_run.join("approved.md"), "# Auto run 22\n").unwrap();
    // `herdr-hub.alpha` comes first in folder order and added the
    // session first, so a rule that lets the first claim win gives the
    // session to it.
    let first_run = test_tools.path().join("herdr-hub.alpha");
    fs::create_dir(&first_run).unwrap();
    let started =
        json!({"at": "2026-11-11T07:00:00Z", "event": "watch_started", "hub": "kanban-hub-4"});
    append_event_line(&first_run, &started);
    let added = json!({"at": "2026-11-11T08:00:00Z", "event": "worker_added", "name": worker});
    append_event_line(&first_run, &added);
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_orphans(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        outcome.lines,
        [format!(
            "skipped {}: auto run under way",
            auto_run.display()
        )]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// An ended run whose sessions cannot be read claims none of them, so
/// `--orphans` must say so and still clean the other ended runs. One
/// damaged old run must not keep every orphan tab open.
#[test]
fn run_clean_orphans_survives_unreadable_ended_run() {
    let mut test_tools = TestTools::new();
    let ended_run = make_open_and_ended_runs(&mut test_tools);
    // The run of `kanban-hub-3`, which ended, with a folder in place of
    // `notes.md`, which fails the read of its sessions.
    let damaged_run = test_tools.path().join("herdr-hub.damaged");
    fs::create_dir_all(damaged_run.join("notes.md")).unwrap();
    let started =
        json!({"at": "2026-11-11T08:00:00Z", "event": "watch_started", "hub": "kanban-hub-3"});
    append_event_line(&damaged_run, &started);
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_orphans(&test_tools.tools(), false, &now).unwrap();

    let skipped = format!("skipped {}: ", damaged_run.display());
    assert!(
        outcome.lines[0].starts_with(&skipped),
        "{:?}",
        outcome.lines
    );
    assert_eq!(
        outcome.lines[1..],
        [
            format!("{}:", ended_run.display()),
            "  closed demo-kb-002-impl: DEMO-KB-002 done".to_owned(),
        ]
    );
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-002-impl"]
    );
}

/// A hub on another machine can carry the name of an ended local run's
/// hub, since each machine numbers its own hubs. That run must stay as
/// the user left it, as any run whose hub ended does.
#[test]
fn run_clean_open_runs_skips_remote_hubs() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    test_tools.herdr.agents.push(Agent {
        machine: Some("other-pc".to_owned()),
        ..make_agent("kanban-hub-2", AgentStatus::Idle)
    });
    make_hub_run(&test_tools, "ended", "kanban-hub-2", "demo-kb-001-impl");
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_open_runs(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(outcome.lines, ["no open hub"]);
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// Each run numbers its hubs from 1, so an ended run can name the hub a
/// newer run has now. The ended run must stay as the user left it, so
/// only the run that named the hub last is cleaned.
#[test]
fn run_clean_open_runs_skips_older_runs() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-002-impl",
        "DEMO-KB-002",
        Stage::Done,
    );
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-1", AgentStatus::Idle));
    // The newer run comes first in folder order, so only the time of
    // the event that named the hub can tell the runs apart.
    let newer_run = make_hub_run(&test_tools, "aanew", "kanban-hub-1", "demo-kb-002-impl");
    let started = r#"{"at":"2026-11-11T09:00:00Z","event":"watch_started","hub":"kanban-hub-1"}"#;
    fs::write(newer_run.join("events.jsonl"), format!("{started}\n")).unwrap();
    let older_run = make_hub_run(&test_tools, "zzold", "kanban-hub-1", "demo-kb-001-impl");
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_open_runs(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        outcome.lines,
        [
            format!(
                "skipped {}: hub kanban-hub-1 belongs to a newer run",
                older_run.display()
            ),
            format!("{}:", newer_run.display()),
            "  closed demo-kb-002-impl: DEMO-KB-002 done".to_owned(),
        ]
    );
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-002-impl"]
    );
}

/// One run that cannot be cleaned must not stop the clean of the other
/// runs, and the job must still fail, so the phone hears of it.
#[test]
fn run_clean_open_runs_survives_failed_run() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-002-impl",
        "DEMO-KB-002",
        Stage::Done,
    );
    for hub in ["kanban-hub-1", "kanban-hub-2"] {
        test_tools
            .herdr
            .agents
            .push(make_agent(hub, AgentStatus::Idle));
    }
    let broken_run = make_hub_run(&test_tools, "broken", "kanban-hub-1", "demo-kb-001-impl");
    // A folder where the notes file belongs makes this run's clean fail.
    fs::create_dir(broken_run.join("notes.md")).unwrap();
    let open_run = make_hub_run(&test_tools, "open", "kanban-hub-2", "demo-kb-002-impl");
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let result = run_clean_open_runs(&test_tools.tools(), false, &now);

    let Err(HubError::PartlyDone { done, error }) = result else {
        panic!("expected PartlyDone");
    };
    assert_eq!(
        done,
        format!(
            "{}:\n  closed demo-kb-002-impl: DEMO-KB-002 done",
            open_run.display()
        )
    );
    assert!(
        error
            .to_string()
            .contains(&broken_run.display().to_string()),
        "{error}"
    );
}

/// The job has no pane of its own, so it must clean each run as from
/// its hub's pane. Without that, a finished auto run's workspaces never
/// close, and the sidebar fills up again.
#[test]
fn run_clean_open_runs_retires_auto_workspaces() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];
    test_tools.own_pane = None;
    // The adopt in this run's log names kanban-hub-4 as its hub. Only
    // `herdr-hub.*` folders count as runs.
    fs::rename(
        test_tools.run_path(),
        test_tools.path().join("herdr-hub.kanban"),
    )
    .unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_open_runs(&test_tools.tools(), false, &now).unwrap();

    let retired = "  closed workspace auto run 21: run over".to_owned();
    assert!(outcome.lines.contains(&retired), "{:?}", outcome.lines);
}

/// A kanban hub's clean closes the auto hub it adopted. The auto run is
/// then not cleaned as from that closed hub's pane, which would judge
/// its sessions with no hub to keep.
#[test]
fn run_clean_open_runs_rechecks_each_hub() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.own_pane = None;
    // This folder comes before `herdr-hub.auto21`, so its clean closes
    // auto-hub-21 before the auto run's turn.
    fs::rename(
        test_tools.run_path(),
        test_tools.path().join("herdr-hub.akanban"),
    )
    .unwrap();
    let auto_run = test_tools.path().join("herdr-hub.auto21");
    let started = r#"{"at":"2026-11-11T08:00:00Z","event":"watch_started","hub":"auto-hub-21"}"#;
    fs::write(auto_run.join("events.jsonl"), format!("{started}\n")).unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_open_runs(&test_tools.tools(), false, &now).unwrap();

    let closed_hub = "  closed auto-hub-21: handed off".to_owned();
    assert!(outcome.lines.contains(&closed_hub), "{:?}", outcome.lines);
    let auto_header = format!("{}:", auto_run.display());
    assert!(!outcome.lines.contains(&auto_header), "{:?}", outcome.lines);
}

/// An auto run's hub runs its cards without the user, so the clean job
/// must leave that run alone until the auto hub sends its end brief.
/// After it, the run is cleaned like any other, or its finished tabs
/// stay open for good.
#[test]
fn run_clean_open_runs_awaits_end_brief() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-002-impl",
        "DEMO-KB-002",
        Stage::Done,
    );
    for hub in ["auto-hub-21", "auto-hub-22"] {
        test_tools
            .herdr
            .agents
            .push(make_agent(hub, AgentStatus::Idle));
    }
    let under_way = make_hub_run(&test_tools, "auto21", "auto-hub-21", "demo-kb-001-impl");
    fs::write(under_way.join("approved.md"), "# Auto run 21\n").unwrap();
    let ended = make_hub_run(&test_tools, "auto22", "auto-hub-22", "demo-kb-002-impl");
    fs::write(ended.join("approved.md"), "# Auto run 22\n").unwrap();
    fs::write(ended.join("report-auto-hub-22.md"), "End brief\n").unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_open_runs(&test_tools.tools(), false, &now).unwrap();

    assert_eq!(
        outcome.lines,
        [
            format!("skipped {}: auto run under way", under_way.display()),
            format!("{}:", ended.display()),
            "  closed demo-kb-002-impl: DEMO-KB-002 done".to_owned(),
        ]
    );
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-002-impl"]
    );
}

/// The tidy pass gets every session on the machine, but `run_clean`
/// must leave another run's parked record to that run, even when its
/// card is done. It must also print no `kept` line for another hub, or
/// every clean lists every hub on the machine.
#[test]
fn run_clean_skips_sessions_outside_its_run() {
    let mut test_tools = TestTools::new();
    // The run's own done worker closes, so the lines show the pass ran.
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-2", AgentStatus::Idle));
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-003".to_owned(), Stage::Done);
    let parked = test_tools.state_folder().join("hub/parked");
    fs::create_dir_all(&parked).unwrap();
    let record = json!({
        "name": "demo-kb-003-auto",
        "session_id": "ses_003",
        "card": "DEMO-KB-003",
        "workspace_label": "DEMO-KB-003 auto",
        "parked_at": "2026-11-10T22:41:00Z",
    });
    fs::write(parked.join("demo-kb-003-auto.json"), record.to_string()).unwrap();

    let outcome = clean(&test_tools, false);

    assert_eq!(outcome.lines, ["closed demo-kb-001-impl: DEMO-KB-001 done"]);
    assert!(read_parked_record(&test_tools, "demo-kb-003-auto").is_some());
}

/// A run also knows a worker by the `notes.md` line `run_launch`
/// wrote, before it ever reports, and an old hub by the `handoff`
/// event that replaced it. Missing either leaves finished tabs open
/// for the user to close by hand. The event counts with or without
/// the programs a newer `hub` saves in it.
#[test]
fn run_clean_closes_sessions_this_run_knows() {
    struct Case {
        name: &'static str,
        session: &'static str,
        file: &'static str,
        text: &'static str,
        line: &'static str,
    }
    let cases = [
        Case {
            name: "launched-worker",
            session: "demo-kb-001-impl",
            file: "notes.md",
            text: "- 2200 started demo-kb-001-impl (w1:demo-kb-001-impl) from demo.md\n",
            line: "closed demo-kb-001-impl: DEMO-KB-001 done",
        },
        Case {
            name: "handed-off-hub",
            session: "kanban-hub-3",
            file: "events.jsonl",
            text: r#"{"at":"2026-11-11T22:00:00Z","event":"handoff","old":"kanban-hub-3","old_session":"ses_kanban-hub-3","tab":"w1:t-kanban-hub-3","new":"kanban-hub-4"}"#,
            line: "closed kanban-hub-3: handed off",
        },
        Case {
            name: "handed-off-hub-with-programs",
            session: "kanban-hub-3",
            file: "events.jsonl",
            text: r#"{"at":"2026-11-11T22:00:00Z","event":"handoff","old":"kanban-hub-3","old_session":"ses_kanban-hub-3","old_program":"opencode","new_program":"pi","tab":"w1:t-kanban-hub-3","new":"kanban-hub-4"}"#,
            line: "closed kanban-hub-3: handed off",
        },
    ];

    for case in cases {
        let mut test_tools = TestTools::new();
        let folder = test_tools.path().to_owned();
        test_tools.herdr.agents.push(Agent {
            session_id: Some(format!("ses_{}", case.session)),
            folders: vec![folder],
            ..make_agent(case.session, AgentStatus::Idle)
        });
        test_tools
            .cards
            .stages
            .insert("DEMO-KB-001".to_owned(), Stage::Done);
        test_tools
            .cards
            .card_notes
            .insert("DEMO-KB-001".to_owned(), CardNote::default());
        fs::write(test_tools.run_path().join(case.file), case.text).unwrap();

        let outcome = clean(&test_tools, false);

        assert_eq!(outcome.lines, [case.line], "{}", case.name);
    }
}

/// An old hub's tab can hold an agent an older run left there, which no
/// current run knows. A done one must close with the old hub, or the tab
/// stays open for good. A working one must keep the tab, or its turn is
/// cut off. When the user's pane keeps the tab, the done one gets no
/// `kept` line, since this run does not know it.
#[test]
fn run_clean_judges_agents_sharing_hub_tab() {
    let cases = [
        (
            "done-worker",
            AgentStatus::Idle,
            false,
            vec!["closed kanban-hub-3, demo-kb-002-auto: handed off, DEMO-KB-002 done"],
            vec!["w1:t-kanban-hub-3"],
        ),
        (
            "working-worker",
            AgentStatus::Working,
            false,
            vec![
                "kept kanban-hub-3: demo-kb-002-auto shares its tab",
                "nothing to close",
            ],
            Vec::new(),
        ),
        (
            "focused-shell",
            AgentStatus::Idle,
            true,
            vec!["kept kanban-hub-3: user in its tab", "nothing to close"],
            Vec::new(),
        ),
    ];

    for (case_name, worker_status, focused_shell, expected_lines, expected_closed) in cases {
        let mut test_tools = TestTools::new();
        let folder = test_tools.path().to_owned();
        test_tools.herdr.agents.push(Agent {
            session_id: Some("ses_kanban-hub-3".to_owned()),
            folders: vec![folder.clone()],
            ..make_agent("kanban-hub-3", AgentStatus::Idle)
        });
        // The worker shares the old hub's tab and never reported to this run.
        test_tools.herdr.agents.push(Agent {
            session_id: Some("ses_demo-kb-002-auto".to_owned()),
            tab_id: "w1:t-kanban-hub-3".to_owned(),
            folders: vec![folder],
            ..make_agent("demo-kb-002-auto", worker_status)
        });
        test_tools
            .cards
            .stages
            .insert("DEMO-KB-002".to_owned(), Stage::Done);
        test_tools
            .cards
            .card_notes
            .insert("DEMO-KB-002".to_owned(), CardNote::default());
        if focused_shell {
            test_tools.herdr.on_list_panes = Some(Box::new(|| {
                vec![Pane {
                    pane_id: "w1:p-user".to_owned(),
                    tab_id: "w1:t-kanban-hub-3".to_owned(),
                    focused: true,
                    has_agent: false,
                }]
            }));
        }
        let handoff = r#"{"at":"2026-11-11T22:00:00Z","event":"handoff","old":"kanban-hub-3","old_session":"ses_kanban-hub-3","tab":"w1:t-kanban-hub-3","new":"kanban-hub-4"}"#;
        fs::write(test_tools.run_path().join("events.jsonl"), handoff).unwrap();

        let outcome = clean(&test_tools, false);

        assert_eq!(outcome.lines, expected_lines, "{case_name}");
        assert_eq!(
            *test_tools.herdr.closed_tabs.borrow(),
            expected_closed,
            "{case_name}"
        );
    }
}

/// Sets up auto run 21 after `kanban-hub-4`, this hub, adopted it.
/// This hub's pane sits in `own_workspace`. Workspace `w2`, "auto run
/// 21", holds the idle old hub `auto-hub-21`. Workspace `w3`,
/// "demo-kb-002 auto", holds the worker `demo-kb-002-auto` on done card
/// DEMO-KB-002 and tab `w3:t-shell` with plain shell pane `w3:p-shell`.
/// The auto run's folder says it started the worker, and the adopt's
/// `handoff` event names that folder.
fn add_adopted_auto_run(
    test_tools: &mut TestTools,
    worker_status: AgentStatus,
    own_workspace: &str,
) {
    let folder = test_tools.path().to_owned();
    let own_pane = format!("{own_workspace}:kanban-hub-4");
    let own_tab = format!("{own_workspace}:t-kanban-hub-4");
    test_tools.own_pane = Some(own_pane.clone());
    test_tools.herdr.agents.push(Agent {
        pane_id: own_pane,
        tab_id: own_tab.clone(),
        workspace_id: own_workspace.to_owned(),
        ..make_agent("kanban-hub-4", AgentStatus::Working)
    });
    for (name, status, workspace) in [
        ("auto-hub-21", AgentStatus::Idle, "w2"),
        ("demo-kb-002-auto", worker_status, "w3"),
    ] {
        test_tools.herdr.agents.push(Agent {
            session_id: Some(format!("ses_{name}")),
            pane_id: format!("{workspace}:{name}"),
            tab_id: format!("{workspace}:t-{name}"),
            workspace_id: workspace.to_owned(),
            folders: vec![folder.clone()],
            ..make_agent(name, status)
        });
    }
    test_tools.herdr.on_list_panes = Some(Box::new(|| {
        vec![Pane {
            pane_id: "w3:p-shell".to_owned(),
            tab_id: "w3:t-shell".to_owned(),
            focused: false,
            has_agent: false,
        }]
    }));
    test_tools.herdr.workspaces = [
        ("w1", "kanban"),
        ("w2", "auto run 21"),
        ("w3", "demo-kb-002 auto"),
    ]
    .map(|(workspace_id, label)| Workspace {
        workspace_id: workspace_id.to_owned(),
        label: label.to_owned(),
    })
    .to_vec();
    let tabs = &mut test_tools.herdr.tabs;
    tabs.insert("w2".to_owned(), vec!["w2:t-auto-hub-21".to_owned()]);
    let worker_tabs = ["w3:t-demo-kb-002-auto", "w3:t-shell"];
    tabs.insert("w3".to_owned(), worker_tabs.map(str::to_owned).to_vec());
    tabs.entry(own_workspace.to_owned())
        .or_default()
        .push(own_tab);
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-002".to_owned(), Stage::Done);
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-002".to_owned(), CardNote::default());
    let auto_run = folder.join("herdr-hub.auto21");
    fs::create_dir(&auto_run).unwrap();
    let started = "- 1047 started demo-kb-002-auto (w3:demo-kb-002-auto) from /h.md\n";
    fs::write(auto_run.join("notes.md"), started).unwrap();
    let adopt = json!({
        "at": "2026-11-11T22:00:00Z",
        "event": "handoff",
        "old": "auto-hub-21",
        "old_session": "ses_auto-hub-21",
        "tab": "w2:t-auto-hub-21",
        "new": "kanban-hub-4",
        "run": auto_run,
    });
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        adopt.to_string(),
    )
    .unwrap();
}

/// A new auto run's hub can carry the name an earlier run's adopted
/// hub had, as when two auto runs each name their hub `auto-hub-21`.
/// The adopt remembers the old hub's session, so the new hub shows
/// its own state and `run_clean` closes neither its tab nor its
/// workspace while its run goes on.
#[test]
fn run_clean_keeps_hub_reusing_adopted_name() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    let reused = test_tools
        .herdr
        .agents
        .iter_mut()
        .find(|agent| agent.name == "auto-hub-21")
        .unwrap();
    reused.session_id = Some("ses_new_auto_hub".to_owned());

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        ["kept auto-hub-21: another hub", "nothing to close"]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// Once an adopted auto hub is done, the hub's tab, a done worker's
/// tab and a tab of a shell at its prompt must close, and so must their
/// workspaces. Otherwise every finished run stays in the user's
/// sidebar.
#[test]
fn run_clean_retires_finished_auto_run_workspaces() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "closed auto-hub-21: handed off",
            "closed demo-kb-002-auto: DEMO-KB-002 done",
            "closed pane w3:p-shell: run over",
            "closed workspace auto run 21: run over",
            "closed workspace demo-kb-002 auto: run over",
        ]
    );
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w2:t-auto-hub-21", "w3:t-demo-kb-002-auto", "w3:t-shell"]
    );
}

/// Retiring starts only once the adopted auto hub is `to-close`. While
/// it still works, the user may still use its run, so no tab in the
/// run's workspaces may close.
#[test]
fn run_clean_keeps_workspaces_while_hub_works() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];
    let agents = &mut test_tools.herdr.agents;
    let old_hub = agents.iter_mut().find(|agent| agent.name == "auto-hub-21");
    old_hub.unwrap().status = AgentStatus::Working;

    clean(&test_tools, false);

    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A finished run's worker workspace can still hold work, such as a
/// worker mid-turn or a shell running a program. Their tabs must stay, and
/// each must get a `kept` line, or the user cannot tell why the
/// workspace stays open.
#[test]
fn run_clean_names_work_keeping_retired_workspace() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Working, "w1");
    test_tools.herdr.program_in_front = vec!["w3:p-shell".to_owned()];

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "closed auto-hub-21: handed off",
            "kept pane w3:p-shell: shell in use",
            "kept demo-kb-002-auto: working",
            "closed workspace auto run 21: run over",
        ]
    );
    assert_eq!(*test_tools.herdr.closed_tabs.borrow(), ["w2:t-auto-hub-21"]);
}

/// A finished worker of the run can stay for a reason, such as work git
/// cannot vouch for. Its `kept` line must name it even though this hub
/// did not start it, or the user cannot tell why the workspace stays.
#[test]
fn run_clean_names_kept_worker_holding_workspace() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];
    let agents = &mut test_tools.herdr.agents;
    let worker = agents
        .iter_mut()
        .find(|agent| agent.name == "demo-kb-002-auto");
    worker.unwrap().folders.clear();

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "closed auto-hub-21: handed off",
            "closed pane w3:p-shell: run over",
            "kept demo-kb-002-auto: git failed",
            "closed workspace auto run 21: run over",
        ]
    );
}

/// A workspace that holds this hub's pane is the user's, not the run's,
/// even when a worker of the run sits there too. Retiring it would
/// close the user's shells, so only the old hub's workspace closes.
#[test]
fn run_clean_keeps_workspace_holding_own_hub() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w3");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "closed auto-hub-21: handed off",
            "closed workspace auto run 21: run over",
        ]
    );
    assert_eq!(*test_tools.herdr.closed_tabs.borrow(), ["w2:t-auto-hub-21"]);
}

/// The desk holds the board and the user's own shell, even after
/// `hub desk add` moved a worker of the run there. Retiring it would
/// close the user's shell tab, and then Herdr would drop the desk.
#[test]
fn run_clean_never_retires_desk_workspace() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];
    // `w3`, which holds the worker and a shell, is the user's desk.
    test_tools.herdr.workspaces[2].label = "desk".to_owned();

    clean(&test_tools, false);

    assert_eq!(*test_tools.herdr.closed_tabs.borrow(), ["w2:t-auto-hub-21"]);
}

/// The user moves sessions to the desk to work in them, and closes
/// them there by hand. Clean must leave each finished one open, and
/// say why, in a dry run as in a real run.
#[test]
fn run_clean_keeps_finished_sessions_in_desk() {
    for dry_run in [false, true] {
        let mut test_tools = TestTools::new();
        add_finished_worker(
            &mut test_tools,
            "demo-kb-001-impl",
            "DEMO-KB-001",
            Stage::Done,
        );
        add_finished_worker(
            &mut test_tools,
            "demo-kb-007-impl",
            "DEMO-KB-007",
            Stage::InReview,
        );
        // `w1`, which holds both workers, is the user's desk.
        test_tools.herdr.workspaces = vec![Workspace {
            workspace_id: "w1".to_owned(),
            label: "desk".to_owned(),
        }];

        let outcome = clean(&test_tools, dry_run);

        assert_eq!(
            outcome.lines,
            [
                "kept demo-kb-001-impl: in your desk",
                "kept demo-kb-007-impl: in your desk",
                "nothing to close",
            ],
            "dry run {dry_run}"
        );
        assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
        assert_eq!(read_parked_record(&test_tools, "demo-kb-007-impl"), None);
    }
}

/// When `HERDR_PANE_ID` names the wrong pane, a hub the user still
/// works in can sit in a run's worker workspace. Retiring that
/// workspace would close the user's tabs there, so a workspace that
/// holds a hub that stays open must keep its tabs.
#[test]
fn run_clean_keeps_workspace_holding_open_hub() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];
    test_tools.herdr.agents.push(Agent {
        pane_id: "w3:kanban-hub-3".to_owned(),
        tab_id: "w3:t-kanban-hub-3".to_owned(),
        workspace_id: "w3".to_owned(),
        ..make_agent("kanban-hub-3", AgentStatus::Working)
    });

    clean(&test_tools, false);

    assert_eq!(*test_tools.herdr.closed_tabs.borrow(), ["w2:t-auto-hub-21"]);
}

/// Without `HERDR_PANE_ID`, clean cannot tell which workspace holds
/// the hub the user works in, so it must retire nothing rather than
/// risk the user's own tabs, and say why. The old hub's tab still
/// closes.
#[test]
fn run_clean_retires_nothing_without_own_pane() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];
    test_tools.own_pane = None;

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "closed auto-hub-21: handed off",
            "kept workspaces of auto-hub-21: this hub's pane is unknown",
        ]
    );
    assert_eq!(*test_tools.herdr.closed_tabs.borrow(), ["w2:t-auto-hub-21"]);
}

/// A failed Herdr list while clean looks for a finished run's
/// workspaces must not stop the clean. The old hub's tab still closes,
/// and a `kept` line says why no workspace closed.
#[test]
fn run_clean_closes_hub_despite_tab_failure() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned()];
    let not_running = HerdrError::Failed("herdr is not running".to_owned());
    test_tools.herdr.fail_next("list_tabs", not_running);

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "closed auto-hub-21: handed off",
            "kept workspaces of auto-hub-21: herdr is not running",
        ]
    );
    assert_eq!(*test_tools.herdr.closed_tabs.borrow(), ["w2:t-auto-hub-21"]);
}

/// Only the workspaces of sessions the auto run started may retire. The
/// user's quiet shell beside a worker the run did not start must stay,
/// or every clean would close the shells in each running session's
/// workspace.
#[test]
fn run_clean_keeps_unstarted_workers_workspace() {
    let mut test_tools = TestTools::new();
    add_adopted_auto_run(&mut test_tools, AgentStatus::Idle, "w1");
    test_tools.herdr.agents.push(Agent {
        pane_id: "w4:demo-kb-009-impl".to_owned(),
        tab_id: "w4:t-demo-kb-009-impl".to_owned(),
        workspace_id: "w4".to_owned(),
        ..make_agent("demo-kb-009-impl", AgentStatus::Idle)
    });
    // Workspace `w4` holds that worker and the user's quiet shell.
    test_tools.herdr.workspaces.push(Workspace {
        workspace_id: "w4".to_owned(),
        label: "demo-kb-009 impl".to_owned(),
    });
    let w4_tabs = ["w4:t-demo-kb-009-impl", "w4:t-shell"];
    test_tools
        .herdr
        .tabs
        .insert("w4".to_owned(), w4_tabs.map(str::to_owned).to_vec());
    test_tools.herdr.on_list_panes = Some(Box::new(|| {
        vec![
            Pane {
                pane_id: "w3:p-shell".to_owned(),
                tab_id: "w3:t-shell".to_owned(),
                focused: false,
                has_agent: false,
            },
            Pane {
                pane_id: "w4:p-shell".to_owned(),
                tab_id: "w4:t-shell".to_owned(),
                focused: false,
                has_agent: false,
            },
        ]
    }));
    test_tools.herdr.quiet_shells = vec!["w3:p-shell".to_owned(), "w4:p-shell".to_owned()];
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-009".to_owned(), Stage::Done);
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-009".to_owned(), CardNote::default());

    clean(&test_tools, false);

    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w2:t-auto-hub-21", "w3:t-demo-kb-002-auto", "w3:t-shell"]
    );
}

/// The hub runs `run_send` as a process of its own, beside `run_clean`.
/// So a message can come in between the verdict and the close or park.
/// Closing then would leave the message for a closed tab. The state is
/// worked out again first.
#[test]
fn run_clean_skips_session_messaged_meanwhile() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    let sends = test_tools.run_path().join("sends");
    test_tools.herdr.on_list_panes = Some(Box::new(move || {
        fs::create_dir_all(&sends).unwrap();
        for name in ["demo-kb-001-impl", "demo-kb-007-impl"] {
            fs::write(sends.join(format!("{name}.20261111-221400.1.held")), "{}").unwrap();
        }
        Vec::new()
    }));

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "kept demo-kb-001-impl: hub",
            "kept demo-kb-007-impl: hub",
            "nothing to close",
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
    assert_eq!(read_parked_record(&test_tools, "demo-kb-007-impl"), None);
}

/// The user can focus a finished agent's pane while the pass parks or
/// closes others, which takes seconds of card calls. The tab keeps the
/// same panes, so only the focus shows the user is there. The tab must
/// stay, or the session the user turned to closes in front of them.
#[test]
fn run_clean_keeps_tab_focused_meanwhile() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    // From the second pane read on, each finished agent's own pane is
    // focused, and no pane comes or goes.
    let reads = Cell::new(0);
    test_tools.herdr.on_list_panes = Some(Box::new(move || {
        reads.set(reads.get() + 1);
        if reads.get() == 1 {
            return Vec::new();
        }
        ["demo-kb-001-impl", "demo-kb-007-impl"]
            .map(|name| Pane {
                pane_id: format!("w1:{name}"),
                tab_id: format!("w1:t-{name}"),
                focused: true,
                has_agent: true,
            })
            .to_vec()
    }));

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "kept demo-kb-001-impl: its tab is now in use",
            "kept demo-kb-007-impl: its tab holds other work",
            "nothing to close",
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A quiet shell in a finished tab can start an agent while the pass
/// parks or closes others. The tab must stay, or the user's new session
/// closes with the finished one.
#[test]
fn run_clean_keeps_tab_of_new_agent() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    test_tools.herdr.quiet_shells = vec!["w1:p-user".to_owned()];
    // The user's pane is a quiet shell at the first pane read and runs
    // an agent from the second read on.
    let reads = Cell::new(0);
    test_tools.herdr.on_list_panes = Some(Box::new(move || {
        reads.set(reads.get() + 1);
        vec![Pane {
            pane_id: "w1:p-user".to_owned(),
            tab_id: "w1:t-demo-kb-001-impl".to_owned(),
            focused: false,
            has_agent: reads.get() > 1,
        }]
    }));

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "kept demo-kb-001-impl: its tab is now in use",
            "nothing to close",
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A finished worker's tab can hold a shell the user opened. The tab
/// may close with the worker only while that shell sits at its prompt,
/// or the user loses the editor or program running in it.
#[test]
fn run_clean_closes_only_quiet_shell_tabs() {
    let make_user_pane = || vec!["w1:p-user".to_owned()];
    let cases = [
        (
            "quiet-shell",
            make_user_pane(),
            Vec::new(),
            vec!["closed demo-kb-001-impl: DEMO-KB-001 done"],
            vec!["w1:t-demo-kb-001-impl"],
        ),
        (
            "editor-in-front",
            Vec::new(),
            make_user_pane(),
            vec![
                "kept demo-kb-001-impl: shell in use in pane w1:p-user",
                "nothing to close",
            ],
            Vec::new(),
        ),
    ];

    for (case_name, quiet_shells, program_in_front, expected_lines, expected_closed) in cases {
        let mut test_tools = TestTools::new();
        add_finished_worker(
            &mut test_tools,
            "demo-kb-001-impl",
            "DEMO-KB-001",
            Stage::Done,
        );
        test_tools.herdr.quiet_shells = quiet_shells;
        test_tools.herdr.program_in_front = program_in_front;
        test_tools.herdr.on_list_panes = Some(Box::new(|| {
            vec![Pane {
                pane_id: "w1:p-user".to_owned(),
                tab_id: "w1:t-demo-kb-001-impl".to_owned(),
                focused: false,
                has_agent: false,
            }]
        }));

        let outcome = clean(&test_tools, false);

        assert_eq!(outcome.lines, expected_lines, "{case_name}");
        assert_eq!(
            *test_tools.herdr.closed_tabs.borrow(),
            expected_closed,
            "{case_name}"
        );
    }
}

/// `run_status` and `run_next` call a session `to-close` whose tab a
/// busy shell keeps, such as an editor beside an old hub. Without a line
/// saying why, `run_clean` prints only `nothing to close`, and the user
/// cannot tell why the tab stays open.
#[test]
fn run_clean_names_session_kept_by_shell() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    // The editor pane is left out of `quiet_shells`, so it runs something.
    test_tools.herdr.on_list_panes = Some(Box::new(|| {
        vec![Pane {
            pane_id: "w1:p-editor".to_owned(),
            tab_id: "w1:t-demo-kb-001-impl".to_owned(),
            focused: false,
            has_agent: false,
        }]
    }));

    for dry_run in [true, false] {
        let outcome = clean(&test_tools, dry_run);

        assert_eq!(
            outcome.lines,
            [
                "kept demo-kb-001-impl: shell in use in pane w1:p-editor",
                "nothing to close",
            ],
            "dry_run {dry_run}"
        );
    }
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A park that fails after saving its record leaves that record beside
/// the running session. The next pass must delete the old record before
/// it parks again, or it deletes the new one and the parked session can
/// never reopen.
#[test]
fn run_clean_parks_session_beside_stale_record() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    let parked = test_tools.state_folder().join("hub/parked");
    fs::create_dir_all(&parked).unwrap();
    let record = json!({
        "name": "demo-kb-007-impl",
        "session_id": "ses_old",
        "card": "DEMO-KB-007",
        "workspace_label": "DEMO-KB-007 impl",
        "parked_at": "2026-11-10T22:41:00Z",
    });
    fs::write(parked.join("demo-kb-007-impl.json"), record.to_string()).unwrap();

    clean(&test_tools, false);

    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-007-impl"]
    );
    let record = read_parked_record(&test_tools, "demo-kb-007-impl").unwrap();
    assert_eq!(record["session_id"], "ses_demo-kb-007-impl");
}

/// A record left by a failed close belongs to a session that is
/// running again. Left in place, it reopens a second agent on the same
/// session once that tab closes by hand.
#[test]
fn run_clean_forgets_live_session_record() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("demo-kb-007-impl", AgentStatus::Working)];
    let parked = test_tools.state_folder().join("hub/parked");
    fs::create_dir_all(&parked).unwrap();
    let record = json!({
        "name": "demo-kb-007-impl",
        "session_id": "ses_007",
        "card": "DEMO-KB-007",
        "workspace_label": "DEMO-KB-007 impl",
        "parked_at": "2026-11-10T22:41:00Z",
    });
    fs::write(parked.join("demo-kb-007-impl.json"), record.to_string()).unwrap();

    let outcome = clean(&test_tools, false);

    assert_eq!(outcome.lines, ["forgot demo-kb-007-impl"]);
    assert_eq!(read_parked_record(&test_tools, "demo-kb-007-impl"), None);
}

/// A parked session's record is its only way back to its OpenCode
/// session. `run_clean` must keep it while the card needs the user's
/// review, or the next message to that session has nothing to reopen.
#[test]
fn run_clean_keeps_record_of_parked_session() {
    let mut test_tools = TestTools::new();
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::InReview);
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), CardNote::default());
    let parked = test_tools.state_folder().join("hub/parked");
    fs::create_dir_all(&parked).unwrap();
    let record = json!({
        "name": "demo-kb-007-impl",
        "session_id": "ses_007",
        "card": "DEMO-KB-007",
        "workspace_label": "DEMO-KB-007 impl",
        "parked_at": "2026-11-10T22:41:00Z",
    });
    fs::write(parked.join("demo-kb-007-impl.json"), record.to_string()).unwrap();
    let archive = test_tools
        .run_path()
        .join("report-demo-kb-007-impl.2214.read");
    fs::write(archive, "PR opened.\n").unwrap();

    let outcome = clean(&test_tools, false);

    assert_eq!(outcome.lines, ["nothing to close"]);
    assert!(read_parked_record(&test_tools, "demo-kb-007-impl").is_some());
}

/// A request file that does not parse may be the approval that keeps
/// a finished session open. Closing anything while it shows could close
/// the session that waits for the user's approval.
#[test]
fn run_clean_closes_nothing_while_requests_unreadable() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir_all(&requests).unwrap();
    fs::write(requests.join("a.json"), "{cut off").unwrap();

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "kept every session: requests: 1 files did not parse",
            "nothing to close",
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A worker whose card's work is over may still be merging another
/// pull request. A request it filed in the last hour must keep its
/// tab through `run_clean`, or the user approves a request whose
/// session is gone.
#[test]
fn run_clean_keeps_worker_with_recent_request() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir_all(&requests).unwrap();
    let request = json!({
        "version": 1,
        "state": "ran",
        "pane_id": "w1:demo-kb-001-impl",
        "created": (Timestamp::now() - SignedDuration::from_mins(10)).to_string(),
    });
    fs::write(requests.join("a.json"), request.to_string()).unwrap();

    let outcome = clean(&test_tools, false);

    assert_eq!(
        outcome.lines,
        [
            "kept demo-kb-001-impl: request in the last hour",
            "nothing to close",
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}
