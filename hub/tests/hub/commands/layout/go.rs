//! Tests of `hub go`.

use hub::external::herdr::{Agent, AgentStatus};
use hub::layout::sidebar::run_go;
use hub::shared::{AgentName, Tools};

use crate::common::{InMemoryHerdr, TestTools, make_agent, make_workspaces};

/// The user presses `ctrl+b shift+h` again and again to move
/// between hubs in sidebar order. A wrong order or a missing wrap
/// leaves a hub they cannot reach by pressing again. Name order
/// differs from sidebar order here, so a sort by name fails.
#[test]
fn run_go_shows_hub_after_focused_one() {
    let cases = [
        ("not-on-a-hub", "demo-kb-001-impl", "kanban-hub-13"),
        ("next-hub", "kanban-hub-13", "auto-hub-1"),
        ("wraps-to-first", "auto-hub-1", "kanban-hub-13"),
    ];

    for (case_name, focused, expected) in cases {
        let agents = [
            ("auto-hub-1", "w3"),
            ("demo-kb-001-impl", "w1"),
            ("kanban-hub-13", "w2"),
        ]
        .into_iter()
        .map(|(name, workspace_id)| Agent {
            workspace_id: workspace_id.to_owned(),
            focused: name == focused,
            ..make_agent(name, AgentStatus::Idle)
        })
        .collect();
        let herdr = InMemoryHerdr {
            agents,
            workspaces: make_workspaces(&["w1", "w2", "w3"]),
            ..InMemoryHerdr::default()
        };
        let test_tools = TestTools::new();
        let tools = Tools {
            herdr: &herdr,
            ..test_tools.tools()
        };

        run_go(&tools, None).unwrap();

        assert_eq!(*herdr.focused.borrow(), [expected], "{case_name}");
    }
}

/// A tab wait tells the user to run `go <name>`, and `hub go <name>`
/// must show that session's tab. Showing the next hub instead leaves the user on the
/// wrong tab.
#[test]
fn run_go_shows_named_session_tab() {
    let herdr = InMemoryHerdr {
        agents: vec![
            make_agent("kanban-hub-13", AgentStatus::Idle),
            make_agent("docs-fix", AgentStatus::Blocked),
        ],
        workspaces: make_workspaces(&["w1"]),
        ..InMemoryHerdr::default()
    };
    let test_tools = TestTools::new();
    let tools = Tools {
        herdr: &herdr,
        ..test_tools.tools()
    };
    let name: AgentName = "docs-fix".parse().unwrap();

    let outcome = run_go(&tools, Some(&name)).unwrap();

    assert_eq!(*herdr.focused.borrow(), ["docs-fix"]);
    assert_eq!(outcome.lines, ["showing docs-fix"]);
}
