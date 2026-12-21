mod common;

use hub::commands::flag::{run_flag, run_unflag};
use hub::external::herdr::{Agent, AgentStatus};
use hub::shared::{AgentName, Tools};

use common::{InMemoryHerdr, TestTools, make_agent};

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

    run_flag(&tools, &name, true).unwrap();
    run_unflag(&tools, &name, true).unwrap();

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

        run_flag(&tools, &name, runs_here).unwrap();
        run_unflag(&tools, &name, runs_here).unwrap();

        assert_eq!(herdr.agent_filters.get(), expected_filters, "{case_name}");
    }
}

/// While the user is away, a flag or unflag on the first front hub
/// writes that row's labels, so it must keep the word away there. A
/// flag on any other session leaves the word out, or that row would
/// read as the hub's.
#[test]
fn run_flag_keeps_away_on_front_hub() {
    let mut test_tools = TestTools::new();
    test_tools.herdr = make_flag_herdr();
    // The hub has its place in the list already, so the "go to" pass
    // writes nothing to its row.
    test_tools.herdr.agents.push(Agent {
        go_to: Some("1-hub-1".to_owned()),
        ..make_agent("kanban-hub-7", AgentStatus::Idle)
    });
    test_tools.save_away_sample("away.json");
    let hub: AgentName = "kanban-hub-7".parse().unwrap();
    let worker: AgentName = "docs-fix".parse().unwrap();

    run_flag(&test_tools.tools(), &hub, true).unwrap();
    run_unflag(&test_tools.tools(), &hub, true).unwrap();
    run_flag(&test_tools.tools(), &worker, true).unwrap();

    assert_eq!(
        *test_tools.herdr.away_panes.borrow(),
        ["w1:kanban-hub-7", "w1:kanban-hub-7"]
    );
}

/// After `hub back`, a flag on the first front hub must leave the word
/// away off its row, or the row would say the user is away while they
/// are at the desk.
#[test]
fn run_flag_leaves_away_off_while_here() {
    let mut test_tools = TestTools::new();
    test_tools.herdr = make_flag_herdr();
    test_tools.herdr.agents.push(Agent {
        go_to: Some("1-hub-1".to_owned()),
        ..make_agent("kanban-hub-7", AgentStatus::Idle)
    });
    test_tools.save_away_sample("away-here.json");
    let hub: AgentName = "kanban-hub-7".parse().unwrap();

    run_flag(&test_tools.tools(), &hub, true).unwrap();

    assert!(test_tools.herdr.away_panes.borrow().is_empty());
}
