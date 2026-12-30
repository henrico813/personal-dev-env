//! Tests of `hub stop`.

use hub::external::cards::Stage;
use hub::external::herdr::{Agent, AgentStatus};
use hub::sessions::closing::run_stop;
use hub::shared::{HubError, Outcome};

use crate::common::{TestTools, make_agent};
use crate::sessions::add_finished_worker;

/// Runs `run_stop` for NAME, past a working agent when `force` is set.
fn stop(test_tools: &TestTools, name: &str, force: bool) -> Result<Outcome, HubError> {
    run_stop(
        &test_tools.tools(),
        &test_tools.run(),
        &name.parse().unwrap(),
        force,
    )
}

/// `hub stop` lets the user close a worker without asking an agent.
/// The card must list the session, or the work cannot go on from the
/// card.
#[test]
fn run_stop_links_card_and_closes_tab() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::Active,
    );

    let outcome = stop(&test_tools, "demo-kb-007-impl", false).unwrap();

    assert_eq!(
        outcome.lines,
        ["stopped demo-kb-007-impl, session saved on DEMO-KB-007"]
    );
    assert_eq!(
        *test_tools.cards.links.borrow(),
        [("DEMO-KB-007".to_owned(), "demo-kb-007-impl".to_owned())]
    );
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-007-impl"]
    );
}

/// Closing a worker in its turn cuts the turn off, so `hub stop` must
/// refuse it and name `--force`, and `--force` must still close it.
#[test]
fn run_stop_needs_force_for_working_agent() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::Active,
    );
    test_tools.herdr.agents[0].status = AgentStatus::Working;

    let refused = stop(&test_tools, "demo-kb-007-impl", false).unwrap_err();
    let closed_before_force = test_tools.herdr.closed_tabs.borrow().len();
    stop(&test_tools, "demo-kb-007-impl", true).unwrap();

    assert_eq!(
        refused.to_string(),
        "demo-kb-007-impl stays: working, add --force to stop it"
    );
    assert_eq!(closed_before_force, 0);
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-007-impl"]
    );
}

/// `hub stop` closes the worker's whole tab. Another agent in that tab
/// must keep it open, even with `--force`, or stopping one worker kills
/// the other's turn.
#[test]
fn run_stop_keeps_tab_with_other_pane() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::Active,
    );
    test_tools.herdr.agents.push(Agent {
        tab_id: "w1:t-demo-kb-007-impl".to_owned(),
        ..make_agent("docs-fix", AgentStatus::Working)
    });

    let error = stop(&test_tools, "demo-kb-007-impl", true).unwrap_err();

    assert_eq!(
        error.to_string(),
        "demo-kb-007-impl stays: its tab holds other work"
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}
