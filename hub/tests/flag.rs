mod common;

use hub::commands::ask::run_ask_session;
use hub::commands::flag::{run_flag, run_unflag};
use hub::external::herdr::{Agent, AgentStatus, HerdrError};
use hub::shared::{AgentName, HubError, Tools};

use common::{
    InMemoryHerdr, TestTools, make_agent, make_time_1830, read_saved_waits, read_wait_log,
};

/// A question file that passes the checks of `hub ask`.
const QUESTION: &str = "## Deploy tonight?\n\
                        \n\
                        Deploy the new model tonight?\n\
                        \n\
                        - A. Deploy from the branch.\n\
                        - B. Wait until you return.\n\
                        \n\
                        Recommended: A, since you test in the morning.\n\
                        If no reply: B.\n";

/// Herdr with one idle agent, `docs-fix`, in pane `w4:p2`.
fn make_flag_herdr() -> InMemoryHerdr {
    InMemoryHerdr {
        agents: vec![Agent {
            pane_id: "w4:p2".to_owned(),
            ..make_agent("docs-fix", AgentStatus::Idle)
        }],
        ..InMemoryHerdr::default()
    }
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

/// Doubles with the first front hub `kanban-hub-7`, while the user is
/// away. The hub has its place in the "go to" list already. `hub flag`
/// syncs the list after the mark, and that sync then writes nothing to
/// the hub's row.
fn make_tools_with_hub_while_away() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.herdr = make_flag_herdr();
    test_tools.herdr.agents.push(Agent {
        go_to: Some("1-hub-1".to_owned()),
        ..make_agent("kanban-hub-7", AgentStatus::Idle)
    });
    test_tools.save_away_sample("away.json");
    test_tools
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

/// An unflag writes the row's labels too. Without the word `away` in
/// that write, the hub's row would stop saying the user is away.
#[test]
fn run_unflag_keeps_away_on_front_hub() {
    let test_tools = make_tools_with_hub_while_away();
    let hub: AgentName = "kanban-hub-7".parse().unwrap();

    run_unflag(
        &test_tools.tools(),
        &hub,
        "answered",
        true,
        &make_time_1830(),
    )
    .unwrap();

    assert_eq!(*test_tools.herdr.away_panes.borrow(), ["w1:kanban-hub-7"]);
}

/// Doubles with the idle agent `docs-fix` in pane `w4:p2`, outside
/// Herdr, so the session that runs the command is `unknown`.
fn make_tools_with_worker() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.herdr = make_flag_herdr();
    test_tools
}

/// A mark with no reason is what a hub handoff could not explain, so
/// the next hub cleared it and the user's wait was lost. A flag with
/// no reason must leave neither a mark nor a record.
#[test]
fn run_flag_without_why_marks_nothing() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();

    let result = run_flag(
        &test_tools.tools(),
        Some(&name),
        " ",
        true,
        None,
        &make_time_1830(),
    );

    let Err(HubError::NotDone(message)) = result else {
        panic!("the flag was not refused");
    };
    assert_eq!(message, "flag needs --why");
    assert!(test_tools.herdr.marks.borrow().is_empty());
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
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

/// The wait log is the only place that says why a wait ended. An
/// unflag with no reason must end nothing, so no wait goes away
/// unexplained.
#[test]
fn run_unflag_without_why_is_refused() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &now,
    )
    .unwrap();

    let result = run_unflag(&test_tools.tools(), &name, "", true, &now);

    let Err(HubError::NotDone(message)) = result else {
        panic!("the unflag was not refused");
    };
    assert_eq!(message, "unflag needs --why");
    assert_eq!(read_saved_waits(test_tools.state_folder()).len(), 1);
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// A session waits for one thing at a time, so a second flag must
/// replace the first, or `hub waiting` names the session twice. The
/// log keeps the old text, since nothing else does.
#[test]
fn run_flag_twice_replaces_and_logs_text() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();

    run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &now,
    )
    .unwrap();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "approve the merge",
        true,
        None,
        &now,
    )
    .unwrap();

    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["text"], "approve the merge");
    let log = read_wait_log(test_tools.state_folder());
    assert_eq!(log[1]["event"], "replaced");
    assert_eq!(log[1]["old_text"], "review the plan");
}

/// Herdr can fail after the wait is saved. The reason must stay
/// saved, so `hub waiting` still tells the user what the session waits
/// on, and the error must say the wait was saved.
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

    let Err(HubError::PartlyDone { done, .. }) = result else {
        panic!("expected PartlyDone");
    };
    assert_eq!(done, "saved the wait flag:docs-fix");
    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["text"], "review the plan");
}

/// Herdr can fail after the wait is ended. The error must say the wait
/// was ended, or the caller runs the unflag again and finds no wait to
/// end.
#[test]
fn run_unflag_ends_wait_when_clear_fails() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &now,
    )
    .unwrap();
    test_tools.herdr.fail_next(
        "clear_marks",
        HerdrError::Failed("herdr is not running".to_owned()),
    );

    let result = run_unflag(&test_tools.tools(), &name, "answered", true, &now);

    let Err(HubError::PartlyDone { done, .. }) = result else {
        panic!("expected PartlyDone");
    };
    assert_eq!(done, "ended the wait flag:docs-fix");
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
}

/// With `--machine` the name is a session on another machine. This
/// PC's session of that name must keep its wait and its reason, or a
/// command meant for the other machine loses a wait here.
#[test]
fn run_flag_and_unflag_keep_local_wait() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &now,
    )
    .unwrap();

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

/// `hub waiting` prints a flag wait as one line, so a reason with a
/// line break would break the list every hub pastes. It must be
/// refused, with no record saved.
#[test]
fn run_flag_refuses_why_with_line_break() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();

    let result = run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan\nand the tests",
        true,
        None,
        &make_time_1830(),
    );

    let Err(HubError::NotDone(message)) = result else {
        panic!("the flag was not refused");
    };
    assert_eq!(message, "--why must be one line");
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
}

/// A session can close while it waits on the user. Its wait must
/// still end with a reason, or `hub waiting` lists it for ever.
#[test]
fn run_unflag_ends_a_gone_sessions_wait() {
    let mut test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &now,
    )
    .unwrap();
    // The session's tab closes, so Herdr no longer has the agent.
    test_tools.herdr.agents.clear();

    run_unflag(&test_tools.tools(), &name, "session closed", true, &now).unwrap();

    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
    let log = read_wait_log(test_tools.state_folder());
    assert_eq!(log[1]["event"], "unflagged");
    assert_eq!(log[1]["reason"], "session closed");
}

/// A mistyped name is no session Herdr knows and has no saved wait.
/// The unflag must fail with Herdr's error, or the caller reads
/// `unflagged` and believes the wait it meant was ended.
#[test]
fn run_unflag_fails_for_an_unknown_session() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fxi".parse().unwrap();
    let now = make_time_1830();

    let result = run_unflag(&test_tools.tools(), &name, "answered", true, &now);

    let is_herdrs_error = matches!(result, Err(HubError::Herdr(HerdrError::Refused { .. })));
    assert!(is_herdrs_error, "the unflag returned {result:?}");
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
    assert!(read_wait_log(test_tools.state_folder()).is_empty());
}

/// A session can hold a flag and a question at once. Ending the flag
/// must keep the question, which only an answer or a drop ends.
#[test]
fn run_unflag_ends_flag_and_no_question() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &now,
    )
    .unwrap();

    run_unflag(&test_tools.tools(), &name, "answered", true, &now).unwrap();

    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["id"], "sq:1");
}
