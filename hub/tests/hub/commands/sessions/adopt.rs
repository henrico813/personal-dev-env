//! Tests of `hub adopt`.

use std::fs;

use hub::external::herdr::{Agent, AgentKind, AgentStatus, HerdrCode};
use hub::sessions::handing_off::run_adopt;
use hub::shared::HubError;
use serde_json::json;

use crate::common::{TestTools, make_agent, make_refusal, make_time, make_workspaces, read_events};

/// Runs `hub adopt NAME`.
fn adopt_session(test_tools: &TestTools, name: &str) -> Result<Vec<String>, HubError> {
    run_adopt(
        &test_tools.tools(),
        &test_tools.run(),
        &name.parse().unwrap(),
        &make_time("2026-11-11T22:14:00+00:00[UTC]"),
    )
    .map(|outcome| outcome.lines)
}

/// A hub started without `hub handoff` leaves the older hub open with
/// no review. Adopting it records the same `handoff` event a handoff
/// writes, so the tidy pass closes the old hub and
/// `hub next --start-reviews` starts its review, which finds the old hub by its session ID.
#[test]
fn run_adopt_records_handoff_with_review() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        Agent {
            session_id: Some("ses_old".to_owned()),
            ..make_agent("kanban-hub-3", AgentStatus::Working)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    adopt_session(&test_tools, "kanban-hub-3").unwrap();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "handoff");
    assert_eq!(events[0]["old"], "kanban-hub-3");
    assert_eq!(events[0]["old_session"], "ses_old");
    assert_eq!(events[0]["tab"], "w1:t-kanban-hub-3");
    assert_eq!(events[0]["new"], "kanban-hub-4");
    let review = events[0]["review"].as_str().unwrap();
    assert!(review.ends_with("20261111-kanban-hub-3-review.md"));
    assert!(
        fs::read_to_string(review)
            .unwrap()
            .contains("--session ses_old")
    );
}

/// The `handoff` event an adopt writes reads each hub's program from
/// the hub's own pane, so the event log names the program each hub
/// ran in, even when Herdr no longer lists the old hub.
#[test]
fn run_adopt_records_old_and_new_program() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        Agent {
            kind: AgentKind::Pi,
            session_id: Some(
                "/tmp/pi/sessions/--tmp-demo--/2026-12-01T10-00-00-000Z_0a1b.jsonl".to_owned(),
            ),
            ..make_agent("kanban-hub-3", AgentStatus::Working)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    adopt_session(&test_tools, "kanban-hub-3").unwrap();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events[0]["old_program"], "pi");
    assert_eq!(events[0]["new_program"], "opencode");
}

/// Adopting the newer hub would make the tidy pass close the newest
/// kanban hub, the one that works the cards now. The command must
/// refuse and record nothing.
#[test]
fn run_adopt_refuses_newer_hub() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-3", AgentStatus::Working),
        Agent {
            session_id: Some("ses_new".to_owned()),
            ..make_agent("kanban-hub-4", AgentStatus::Working)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-3".to_owned());

    let error = adopt_session(&test_tools, "kanban-hub-4").unwrap_err();

    assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
    assert!(read_events(&test_tools.run_path()).is_empty());
}

/// An auto hub hands off to no one, so before, nothing closed it once
/// its run was over. The front hub adopts it, which records the
/// `handoff` event that lets the tidy pass close it. Before its end
/// brief, an idle auto hub may only be between turns, and adopting it
/// would close an auto run still at work.
#[test]
fn run_adopt_needs_auto_hub_end_brief() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        Agent {
            session_id: Some("ses_auto".to_owned()),
            ..make_agent("auto-hub-2", AgentStatus::Idle)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    let early = adopt_session(&test_tools, "auto-hub-2");
    fs::write(
        test_tools.run_path().join("report-auto-hub-2.1200.read"),
        "done",
    )
    .unwrap();
    adopt_session(&test_tools, "auto-hub-2").unwrap();

    assert!(matches!(early, Err(HubError::NotDone(_))), "{early:?}");
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "handoff");
    assert_eq!(events[0]["old"], "auto-hub-2");
}

/// Adopting an auto hub must record the run folder whose log names it,
/// so `hub clean` can close that run's workspaces. Adopting a kanban
/// hub must record none, or clean would close the user's own tabs.
#[test]
fn run_adopt_records_only_auto_hub_run() {
    let cases = [("auto-hub-2", true), ("kanban-hub-3", false)];

    for (old, records_run) in cases {
        let mut test_tools = TestTools::new();
        test_tools.herdr.agents = vec![
            make_agent("kanban-hub-4", AgentStatus::Working),
            Agent {
                session_id: Some("ses_old".to_owned()),
                ..make_agent(old, AgentStatus::Idle)
            },
        ];
        test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());
        let end_brief = test_tools
            .run_path()
            .join(format!("report-{old}.1200.read"));
        fs::write(end_brief, "done").unwrap();
        let old_run = test_tools.path().join("herdr-hub.old");
        fs::create_dir(&old_run).unwrap();
        let started = json!({"at": "2026-11-11T20:00:00Z", "event": "watch_started", "hub": old});
        fs::write(old_run.join("events.jsonl"), format!("{started}\n")).unwrap();

        adopt_session(&test_tools, old).unwrap();

        let events = read_events(&test_tools.run_path());
        let expected = records_run.then(|| old_run.to_str().unwrap());
        assert_eq!(events[0]["run"].as_str(), expected, "{old}");
    }
}

/// A worker the hub did not start with `hub launch`, such as one the
/// user started by hand, is watched only once the hub adopts it.
/// Adopting it records only the worker. A `handoff` event would make
/// the tidy pass close the worker and start a review of it.
#[test]
fn run_adopt_records_worker_without_handoff() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        make_agent("docs-fix", AgentStatus::Idle),
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    let lines = adopt_session(&test_tools, "docs-fix").unwrap();

    assert_eq!(lines, ["adopted worker docs-fix; hub watch watches it now"]);
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "worker_added");
    assert_eq!(events[0]["name"], "docs-fix");
}

/// A hub `kanban-hub-4` in its own pane that can adopt `kanban-hub-3`,
/// both in workspace `w1`, below a worker's workspace `w2`.
fn make_adopt_tools() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        Agent {
            session_id: Some("ses_old".to_owned()),
            ..make_agent("kanban-hub-3", AgentStatus::Working)
        },
    ];
    test_tools.herdr.workspaces = make_workspaces(&["w2", "w1"]);
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());
    test_tools
}

/// A hub the user started by hand runs `hub adopt` first. Adopting
/// puts the hubs' workspace above the workers', so that hub's sidebar
/// is right without anyone running `hub gather`.
#[test]
fn run_adopt_gathers_hubs_silently() {
    let test_tools = make_adopt_tools();

    let lines = adopt_session(&test_tools, "kanban-hub-3").unwrap();

    assert_eq!(
        *test_tools.herdr.moves.borrow(),
        [(vec!["w1".to_owned()], "w2".to_owned())]
    );
    assert_eq!(lines.len(), 1);
}

/// The adoption is recorded before the gather runs, so a sidebar
/// problem must not read as a failed adoption that the hub retries.
#[test]
fn run_adopt_warns_when_gather_fails() {
    let test_tools = make_adopt_tools();
    test_tools.herdr.fail_next(
        "move_workspaces",
        make_refusal(HerdrCode::Other(String::new())),
    );

    let lines = adopt_session(&test_tools, "kanban-hub-3").unwrap();

    assert!(lines[0].starts_with("adopted kanban-hub-3; "));
    assert_eq!(
        lines[1],
        "could not put the hubs on top: Herdr said no; hub gather tries again"
    );
    assert_eq!(read_events(&test_tools.run_path()).len(), 1);
}
