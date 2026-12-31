//! Tests of `hub desk`.

use std::collections::BTreeMap;
use std::path::Path;

use hub::external::herdr::{Agent, AgentStatus, Herdr, Workspace};
use hub::layout::sidebar::{run_desk, run_desk_move};
use hub::shared::{AgentName, Tools};

use crate::common::{InMemoryHerdr, TestTools, make_agent, make_workspaces};

/// The desk's first tab shows on the phone, so the board must run
/// there and the shell must come second. A board in the shell's
/// place leaves the user with a bare prompt on the phone.
#[test]
fn run_desk_makes_board_then_shell() {
    let herdr = InMemoryHerdr {
        workspaces: make_workspaces(&["w1"]),
        ..InMemoryHerdr::default()
    };
    let test_tools = TestTools::new();
    let tools = Tools {
        herdr: &herdr,
        ..test_tools.tools()
    };

    run_desk(&tools, Path::new("/home/u")).unwrap();

    let created = herdr.created_workspaces.borrow();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].label, "desk");
    assert_eq!(
        *herdr.ran_in_panes.borrow(),
        [("new:p-desk".to_owned(), "hub board".to_owned())]
    );
    let tabs = herdr.created_tabs.borrow();
    assert_eq!(tabs.len(), 1);
    assert_eq!(
        (tabs[0].0.as_str(), tabs[0].1.label.as_str()),
        ("new", "shell")
    );
}

/// The user runs `hub desk` to open the desk or bring it back, so
/// the desk must land at the top, right below the kanban hubs,
/// whether it was just made or already open, and with no hub
/// running. A desk made twice, or left where Herdr put it, sends the
/// user scrolling again.
#[test]
fn run_desk_puts_desk_below_kanban_hubs() {
    let cases = [
        (
            "made-below-kanban-hub",
            vec![
                Agent {
                    workspace_id: "w1".to_owned(),
                    ..make_agent("kanban-hub-13", AgentStatus::Working)
                },
                Agent {
                    workspace_id: "w2".to_owned(),
                    ..make_agent("demo-kb-001-impl", AgentStatus::Idle)
                },
            ],
            vec![("w1", "kanban"), ("w2", "DEMO-KB-001 impl")],
            (vec!["w1", "new"], "w2"),
        ),
        (
            "open-desk-top-without-hub",
            vec![Agent {
                workspace_id: "w1".to_owned(),
                ..make_agent("demo-kb-001-impl", AgentStatus::Idle)
            }],
            vec![("w1", "DEMO-KB-001 impl"), ("w2", "desk")],
            (vec!["w2"], "w1"),
        ),
    ];

    for (case_name, agents, workspaces, (block, before)) in cases {
        let herdr = InMemoryHerdr {
            agents,
            workspaces: workspaces
                .into_iter()
                .map(|(id, label)| Workspace {
                    workspace_id: id.to_owned(),
                    label: label.to_owned(),
                })
                .collect(),
            ..InMemoryHerdr::default()
        };
        let test_tools = TestTools::new();
        let tools = Tools {
            herdr: &herdr,
            ..test_tools.tools()
        };

        run_desk(&tools, Path::new("/home/u")).unwrap();

        let block: Vec<String> = block.into_iter().map(str::to_owned).collect();
        assert_eq!(
            *herdr.moves.borrow(),
            [(block, before.to_owned())],
            "{case_name}"
        );
    }
}

/// Herdr with a worker workspace `w2` and the desk, `w4`, holding
/// `agents` in `desk_tabs` order.
fn make_desk_herdr(agents: Vec<Agent>, desk_tabs: &[&str]) -> InMemoryHerdr {
    InMemoryHerdr {
        agents,
        workspaces: [
            make_workspaces(&["w2"]),
            vec![Workspace {
                workspace_id: "w4".to_owned(),
                label: "desk".to_owned(),
            }],
        ]
        .concat(),
        tabs: BTreeMap::from([(
            "w4".to_owned(),
            desk_tabs.iter().map(|tab| (*tab).to_owned()).collect(),
        )]),
        ..InMemoryHerdr::default()
    }
}

/// An agent named `name` in workspace `workspace_id`, in tab
/// `<workspace_id>:t-<name>`.
fn make_agent_in(name: &str, workspace_id: &str) -> Agent {
    Agent {
        workspace_id: workspace_id.to_owned(),
        tab_id: format!("{workspace_id}:t-{name}"),
        ..make_agent(name, AgentStatus::Idle)
    }
}

/// The user's agent name, parsed as `hub` parses it.
fn parse_name(text: &str) -> AgentName {
    text.parse().unwrap()
}

/// The user counts places among the desk's agents, but Herdr counts
/// every tab, the board's and the shell's too, and puts a moved tab
/// before the index it is given. Each move must land at the place
/// asked for, or the agent goes above the board or one place off.
#[test]
fn run_desk_move_puts_agent_at_place() {
    let cases = [
        ("up", "desk-c", 1, ["desk-c", "desk-a", "desk-b"]),
        ("down", "desk-a", 3, ["desk-b", "desk-c", "desk-a"]),
    ];

    for (case_name, name, place, expected_order) in cases {
        let herdr = make_desk_herdr(
            vec![
                make_agent_in("desk-a", "w4"),
                make_agent_in("desk-b", "w4"),
                make_agent_in("desk-c", "w4"),
            ],
            &[
                "w4:t-board",
                "w4:t-shell",
                "w4:t-desk-a",
                "w4:t-desk-b",
                "w4:t-desk-c",
            ],
        );
        let test_tools = TestTools::new();
        let tools = Tools {
            herdr: &herdr,
            ..test_tools.tools()
        };

        run_desk_move(&tools, &parse_name(name), place).unwrap();

        let expected_tabs: Vec<String> = ["board", "shell"]
            .into_iter()
            .chain(expected_order)
            .map(|tab| format!("w4:t-{tab}"))
            .collect();
        assert_eq!(herdr.list_tabs("w4").unwrap(), expected_tabs, "{case_name}");
    }
}
