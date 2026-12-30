//! Tests of `hub unflag`.

use hub::decisions::asking::run_ask_session;
use hub::external::herdr::{AgentStatus, HerdrError};
use hub::layout::needs_you::run_unflag;
use hub::shared::{AgentName, HubError};

use crate::commands::layout::{
    make_tools_with_hub_while_away, make_tools_with_worker, set_worker_flag,
};
use crate::commands::{make_invocation, run_hub};
use crate::common::{
    QUESTION, TestTools, make_agent, make_time_1830, read_saved_waits, read_wait_log,
};

/// `hub unflag` with no `--machine` ends the wait that `hub flag`
/// saved on this machine. A wait left open keeps the session on the
/// user's wait list after the user dealt with it.
#[test]
fn unflag_without_machine_ends_the_wait() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    let invocation = make_invocation(&test_tools);
    run_hub(&invocation, &["flag", "docs-fix", "--why", "PR is ready"]).unwrap();

    let lines = run_hub(&invocation, &["unflag", "docs-fix", "--why", "merged"]).unwrap();

    assert_eq!(lines[0], "unflagged docs-fix");
    let waits = read_saved_waits(test_tools.state_folder());
    assert!(waits.is_empty(), "{waits:?}");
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

/// The wait log is the only place that says why a wait ended. An
/// unflag with no reason must end nothing, so no wait goes away
/// unexplained.
#[test]
fn run_unflag_without_why_is_refused() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    set_worker_flag(&test_tools, "review the plan");

    let result = run_unflag(&test_tools.tools(), &name, "", true, &now);

    let Err(HubError::NotDone(message)) = result else {
        panic!("the unflag was not refused");
    };
    assert_eq!(message, "unflag needs --why");
    assert_eq!(read_saved_waits(test_tools.state_folder()).len(), 1);
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// The user unflags a session flagged before waits were saved. The
/// unflag clears the mark itself, so the first pass that follows must
/// save no `flagged before 1.0` wait for the session just unflagged.
#[test]
fn run_unflag_saves_no_old_mark_wait() {
    let mut test_tools = make_tools_with_worker();
    test_tools.herdr.agents[0].marked = true;
    test_tools.herdr.agents[0].marked_on_idle_or_done = true;
    let name: AgentName = "docs-fix".parse().unwrap();

    run_unflag(
        &test_tools.tools(),
        &name,
        "answered",
        true,
        &make_time_1830(),
    )
    .unwrap();

    assert_eq!(*test_tools.herdr.cleared.borrow(), ["w4:p2"]);
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
}

/// Herdr can fail after the wait is ended. The error must say the wait
/// was ended, or the caller runs the unflag again and finds no wait to
/// end.
#[test]
fn run_unflag_ends_wait_when_clear_fails() {
    let test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    set_worker_flag(&test_tools, "review the plan");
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

/// A session can close while it waits on the user. Its wait must
/// still end with a reason, or `hub waiting` lists it for ever.
#[test]
fn run_unflag_ends_a_gone_sessions_wait() {
    let mut test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    set_worker_flag(&test_tools, "review the plan");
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
    set_worker_flag(&test_tools, "review the plan");

    run_unflag(&test_tools.tools(), &name, "answered", true, &now).unwrap();

    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["id"], "sq:1");
}
