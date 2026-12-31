//! Tests of `hub flag`.

use std::process::Command;

use hub::external::herdr::{Agent, AgentStatus, HerdrError};
use hub::layout::needs_you::{run_flag, run_unflag};
use hub::shared::{AgentName, HubError, Tools};

use crate::commands::layout::{
    make_flag_herdr, make_tools_with_hub_while_away, make_tools_with_worker, set_worker_flag,
};
use crate::commands::{make_invocation, run_hub};
use crate::common::{
    TempFolder, TestTools, make_agent, make_time_1830, read_migrated, read_saved_waits,
    read_script_calls, read_wait_log,
};

/// `hub flag` with no `--machine` flags a session on this machine, so
/// it saves a wait. With none saved, the session never shows as
/// waiting on the user.
#[test]
fn flag_without_machine_saves_a_wait() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    let args = ["flag", "docs-fix", "--why", "PR is ready"];

    let lines = run_hub(&make_invocation(&test_tools), &args).unwrap();

    assert_eq!(lines[0], "flagged docs-fix");
    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1, "{waits:?}");
    assert_eq!(waits[0]["text"], "PR is ready");
}

/// A remote hub's `hub --machine east flag NAME` must mark the
/// session on that machine. Without `--machine` Herdr looks the name up
/// on this machine, so a local session with the same name gets the mark
/// instead.
#[test]
fn hub_flag_sends_machine_to_herdr() {
    let folder = TempFolder::new();
    let answer = r#"{"result":{"agent":{"name":"docs-fix","agent":"opencode",
        "agent_status":"idle","pane_id":"w4:p2","workspace_id":"w4","tab_id":"w4:t2",
        "focused":false,"state_change_seq":1288}}}"#;
    let script = folder.write_script("herdr", answer, "", 0);

    // The child gets only these variables, so the user's own Herdr is
    // never reached.
    let output = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["--machine", "east", "flag", "docs-fix", "--why", "x"])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env("HOME", folder.path())
        .env("HERDR_SOCKET_PATH", folder.path().join("herdr.sock"))
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(
        read_script_calls(&script)[0],
        ["--machine", "east", "agent", "get", "docs-fix"]
    );
}

/// The user flags a session to see "needs you" in the sidebar, and
/// unflags it after. Herdr marks panes, so the agent name in place of
/// its pane ID marks nothing. Which states show the mark is the
/// `choose_marked_states` unit test's job.
#[test]
fn run_flag_marks_pane_and_unflag_clears() {
    let herdr = make_flag_herdr();
    let test_tools = TestTools::new();
    let tools = Tools {
        herdr: &herdr,
        ..test_tools.tools()
    };
    let name: AgentName = "docs-fix".parse().unwrap();

    let now = make_time_1830();

    run_flag(&tools, Some(&name), "review the plan", true, None, &now).unwrap();
    run_unflag(&tools, &name, "answered", true, &now).unwrap();

    assert_eq!(herdr.marks.borrow().len(), 1);
    assert_eq!(herdr.marks.borrow()[0].0, "w4:p2");
    assert_eq!(*herdr.cleared.borrow(), ["w4:p2"]);
}

/// A flag or unflag moves the session in the "go to" list at once,
/// even after Herdr lost the agent filter. With `--machine`, this
/// machine's pass would read the wrong run folders and clear the
/// other machine's tags, so it must not run.
#[test]
fn run_flag_filters_list_only_here() {
    let cases = [("this-machine", true, 2), ("other-machine", false, 0)];

    for (case_name, runs_here, expected_filters) in cases {
        let herdr = make_flag_herdr();
        let test_tools = TestTools::new();
        let tools = Tools {
            herdr: &herdr,
            ..test_tools.tools()
        };
        let name: AgentName = "docs-fix".parse().unwrap();

        let now = make_time_1830();

        run_flag(
            &tools,
            Some(&name),
            "review the plan",
            runs_here,
            None,
            &now,
        )
        .unwrap();
        run_unflag(&tools, &name, "answered", runs_here, &now).unwrap();

        assert_eq!(herdr.agent_filters.get(), expected_filters, "{case_name}");
    }
}

/// While the user is away, a flag on the first front hub writes that
/// row's labels, so it must keep the word `away` there. A flag on any
/// other session leaves the word out, or that row would read as the
/// hub's.
#[test]
fn run_flag_marks_only_front_hub_away() {
    let test_tools = make_tools_with_hub_while_away();
    let hub: AgentName = "kanban-hub-7".parse().unwrap();
    let worker: AgentName = "docs-fix".parse().unwrap();

    let now = make_time_1830();

    run_flag(
        &test_tools.tools(),
        Some(&hub),
        "pick a card",
        true,
        None,
        &now,
    )
    .unwrap();
    run_flag(
        &test_tools.tools(),
        Some(&worker),
        "review the plan",
        true,
        None,
        &now,
    )
    .unwrap();

    assert_eq!(*test_tools.herdr.away_panes.borrow(), ["w1:kanban-hub-7"]);
}

/// A mark with no reason is what a hub handoff could not explain, so
/// the next hub cleared it and the user's wait was lost. A reason with
/// a line break would break the list `hub waiting` prints. Either must
/// leave neither a mark nor a record.
#[test]
fn run_flag_refuses_unusable_why() {
    let cases = [
        ("blank", " ", "flag needs --why"),
        (
            "line-break",
            "review the plan\nand the tests",
            "--why must be one line",
        ),
    ];
    for (case, why, refusal) in cases {
        let test_tools = make_tools_with_worker();
        let name: AgentName = "docs-fix".parse().unwrap();
        let now = make_time_1830();

        let result = run_flag(&test_tools.tools(), Some(&name), why, true, None, &now);

        let Err(HubError::NotDone(message)) = result else {
            panic!("{case}: the flag was not refused");
        };
        assert_eq!(message, refusal, "{case}");
        assert!(test_tools.herdr.marks.borrow().is_empty(), "{case}");
        assert!(
            read_saved_waits(test_tools.state_folder()).is_empty(),
            "{case}"
        );
    }
}

/// A worker that must wait on the user flags itself and knows no
/// other name to pass. The wait must name the worker's own session,
/// or `hub waiting` sends the user to the wrong tab.
#[test]
fn run_flag_without_name_flags_caller() {
    let mut test_tools = make_tools_with_worker();
    test_tools.own_pane = Some("w4:p2".to_owned());

    run_flag(
        &test_tools.tools(),
        None,
        "review the plan",
        true,
        None,
        &make_time_1830(),
    )
    .unwrap();

    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["id"], "flag:docs-fix");
    assert_eq!(waits[0]["text"], "review the plan");
    assert_eq!(test_tools.herdr.marks.borrow()[0].0, "w4:p2");
}

/// A session waits for one thing at a time, so a second flag must
/// replace the first, or `hub waiting` names the session twice. The
/// log keeps the old text, since nothing else does.
#[test]
fn run_flag_twice_replaces_and_logs_text() {
    let test_tools = make_tools_with_worker();

    set_worker_flag(&test_tools, "review the plan");
    set_worker_flag(&test_tools, "approve the merge");

    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["text"], "approve the merge");
    let log = read_wait_log(test_tools.state_folder());
    assert_eq!(log[1]["event"], "replaced");
    assert_eq!(log[1]["old_text"], "review the plan");
}

/// Herdr can fail after the wait is saved. The reason must stay
/// saved, so `hub waiting` still tells the user what the session waits
/// on, and the command succeeds with a last line that says the marks
/// are not synced.
#[test]
fn run_flag_keeps_wait_when_mark_fails() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    test_tools.herdr.fail_next(
        "mark_needs_you",
        HerdrError::Failed("herdr is not running".to_owned()),
    );

    let result = run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &make_time_1830(),
    );

    let outcome = result.unwrap();
    assert_eq!(
        outcome.lines.last().unwrap(),
        "Marks not synced: herdr is not running"
    );
    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["text"], "review the plan");
}

/// A first pass that went on after a failed read of Herdr's agents
/// would write `migrated` with no wait, and the next pass would clear
/// every mark set before the update. The failed read ends the sync
/// before any write, so the marked session can still get its wait.
#[test]
fn run_flag_keeps_marks_when_list_fails() {
    let mut test_tools = make_tools_with_worker();
    test_tools.herdr.agents.push(Agent {
        marked: true,
        marked_on_idle_or_done: true,
        ..make_agent("lint-fix", AgentStatus::Idle)
    });
    let name: AgentName = "docs-fix".parse().unwrap();
    test_tools.herdr.fail_next(
        "list_agents",
        HerdrError::Failed("herdr is not running".to_owned()),
    );

    let result = run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &make_time_1830(),
    );

    let outcome = result.unwrap();
    assert_eq!(
        outcome.lines.last().unwrap(),
        "Marks not synced: herdr is not running"
    );
    assert!(!read_migrated(&test_tools));
    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["session"], "docs-fix");
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// With `--machine` the name is a session on another machine. This
/// PC's session of that name must keep its wait and its reason, or a
/// command meant for the other machine loses a wait here.
#[test]
fn run_flag_for_machine_keeps_local_wait() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    set_worker_flag(&test_tools, "review the plan");

    run_flag(
        &test_tools.tools(),
        Some(&name),
        "approve the merge",
        false,
        None,
        &now,
    )
    .unwrap();
    run_unflag(&test_tools.tools(), &name, "answered", false, &now).unwrap();

    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["text"], "review the plan");
}
