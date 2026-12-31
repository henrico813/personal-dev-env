//! Tests of `hub gather`.

use std::collections::BTreeMap;
use std::path::Path;

use hub::external::herdr::{Agent, AgentStatus, Workspace};
use hub::layout::sidebar::{run_desk, run_gather};
use hub::shared::{HubError, Tools};

use crate::common::{InMemoryHerdr, TestTools, make_agent, make_workspaces, run_hub_next};

/// `hub handoff`, `hub adopt` and `hub auto now` gather, so the
/// hubs sit together at the top of the sidebar. Herdr refuses a
/// block that names a workspace twice or goes before one of its
/// own members, and that refusal is what would leave the hubs
/// below the workers.
#[test]
fn run_gather_moves_hub_workspaces_to_top() {
    let herdr = InMemoryHerdr {
        agents: vec![
            Agent {
                workspace_id: "w3".to_owned(),
                ..make_agent("auto-hub-1", AgentStatus::Done)
            },
            Agent {
                workspace_id: "w3".to_owned(),
                ..make_agent("auto-hub-2", AgentStatus::Done)
            },
            Agent {
                workspace_id: "w2".to_owned(),
                ..make_agent("demo-kb-001-impl", AgentStatus::Idle)
            },
            Agent {
                workspace_id: "w1".to_owned(),
                ..make_agent("kanban-hub-13", AgentStatus::Working)
            },
        ],
        workspaces: make_workspaces(&["w1", "w2", "w3"]),
        ..InMemoryHerdr::default()
    };
    let test_tools = TestTools::new();
    let tools = Tools {
        herdr: &herdr,
        ..test_tools.tools()
    };

    run_gather(&tools).unwrap();

    assert_eq!(
        *herdr.moves.borrow(),
        [(vec!["w1".to_owned(), "w3".to_owned()], "w2".to_owned())]
    );
}

/// Gathering marks each flagged idle session again. While the user
/// is away, only the first front hub's row gets the word `away`,
/// from its mark and its tag. On a second hub's row it would point
/// the user at the wrong hub.
#[test]
fn run_gather_marks_only_first_hub_away() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        Agent {
            session_id: Some("ses_main".to_owned()),
            marked: true,
            ..make_agent("kanban-hub-7", AgentStatus::Idle)
        },
        Agent {
            session_id: Some("ses_side".to_owned()),
            marked: true,
            ..make_agent("side-hub-3", AgentStatus::Idle)
        },
    ];
    test_tools.herdr.workspaces = make_workspaces(&["w1"]);
    run_hub_next(&mut test_tools, "main", "ses_main");
    run_hub_next(&mut test_tools, "side", "ses_side");
    test_tools.save_away_sample("away.json");

    run_gather(&test_tools.tools()).unwrap();

    assert_eq!(test_tools.herdr.marks.borrow().len(), 2);
    assert_eq!(
        *test_tools.herdr.away_panes.borrow(),
        ["w1:kanban-hub-7", "w1:kanban-hub-7"]
    );
}

/// With no hub running, `gather` must stop with exit 3 and move
/// nothing. Otherwise it reports "at the top" while no hub
/// moved.
#[test]
fn run_gather_stops_when_no_hub_runs() {
    let herdr = InMemoryHerdr {
        agents: vec![make_agent("demo-kb-001-impl", AgentStatus::Idle)],
        workspaces: make_workspaces(&["w1", "w2"]),
        ..InMemoryHerdr::default()
    };
    let test_tools = TestTools::new();
    let tools = Tools {
        herdr: &herdr,
        ..test_tools.tools()
    };

    let error = run_gather(&tools).unwrap_err();

    assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
    assert!(herdr.moves.borrow().is_empty());
}

/// The user finds the kanban hub at the very top and the desk right
/// below it, on the phone as on the laptop. The other hubs follow.
/// A desk or hub left among the workers, or out of this order, sends
/// the user scrolling again.
#[test]
fn run_gather_orders_kanban_hubs_desk_others() {
    let herdr = InMemoryHerdr {
        agents: vec![
            Agent {
                workspace_id: "w2".to_owned(),
                ..make_agent("demo-kb-001-impl", AgentStatus::Idle)
            },
            Agent {
                workspace_id: "w3".to_owned(),
                ..make_agent("auto-hub-1", AgentStatus::Done)
            },
            Agent {
                workspace_id: "w4".to_owned(),
                ..make_agent("kanban-hub-13", AgentStatus::Working)
            },
        ],
        workspaces: vec![
            Workspace {
                workspace_id: "w1".to_owned(),
                label: "desk".to_owned(),
            },
            Workspace {
                workspace_id: "w2".to_owned(),
                label: "DEMO-KB-001 impl".to_owned(),
            },
            Workspace {
                workspace_id: "w3".to_owned(),
                label: "auto".to_owned(),
            },
            Workspace {
                workspace_id: "w4".to_owned(),
                label: "kanban".to_owned(),
            },
        ],
        ..InMemoryHerdr::default()
    };
    let test_tools = TestTools::new();
    let tools = Tools {
        herdr: &herdr,
        ..test_tools.tools()
    };

    run_gather(&tools).unwrap();

    assert_eq!(
        *herdr.moves.borrow(),
        [(
            vec!["w4".to_owned(), "w1".to_owned(), "w3".to_owned()],
            "w2".to_owned()
        )]
    );
}

/// A hub that starts alone gathers while every workspace holds a
/// hub. Herdr refuses a block placed before one of its own
/// members, so a move then would fail each such start.
#[test]
fn run_gather_leaves_hub_only_sidebar_alone() {
    let herdr = InMemoryHerdr {
        agents: vec![
            make_agent("kanban-hub-13", AgentStatus::Idle),
            Agent {
                workspace_id: "w2".to_owned(),
                ..make_agent("auto-hub-1", AgentStatus::Done)
            },
        ],
        workspaces: make_workspaces(&["w1", "w2"]),
        ..InMemoryHerdr::default()
    };
    let test_tools = TestTools::new();
    let tools = Tools {
        herdr: &herdr,
        ..test_tools.tools()
    };

    run_gather(&tools).unwrap();

    assert!(herdr.moves.borrow().is_empty());
}

/// Runs one sidebar command and fails the test on its error.
type RunCommand = fn(&Tools<'_>);

/// An agent named `name` in the desk, workspace `w4`, in tab
/// `w4:t-<name>`.
fn make_desk_agent(name: &str) -> Agent {
    Agent {
        workspace_id: "w4".to_owned(),
        tab_id: format!("w4:t-{name}"),
        ..make_agent(name, AgentStatus::Idle)
    }
}

/// Each hub start gathers, and the user runs `desk`. Both must tag
/// only the newest kanban hub as the front hub and each desk agent by
/// its tab, clear the tokens a handed-off hub and an auto hub kept,
/// mark a flagged worker again, then filter the agent list once.
/// A missing tag drops a row from the user's "go to" list, a kept
/// one leaves an old hub above the desk, and a desk sorted by name
/// breaks the user's tab order. A token already right gets no write,
/// since `hub watch` runs this every 5 seconds.
#[test]
fn gather_and_desk_fill_go_to_list() {
    let cases: [(&str, RunCommand); 2] = [
        ("gather", |tools| {
            run_gather(tools).unwrap();
        }),
        ("desk", |tools| {
            run_desk(tools, Path::new("/home/u")).unwrap();
        }),
    ];

    for (case_name, run) in cases {
        let herdr = InMemoryHerdr {
            agents: vec![
                Agent {
                    workspace_id: "w3".to_owned(),
                    go_to: Some("3-hub".to_owned()),
                    ..make_agent("auto-hub-1", AgentStatus::Done)
                },
                Agent {
                    workspace_id: "w2".to_owned(),
                    ..make_agent("demo-kb-001-impl", AgentStatus::Idle)
                },
                Agent {
                    workspace_id: "w2".to_owned(),
                    marked: true,
                    ..make_agent("demo-kb-002-review", AgentStatus::Done)
                },
                Agent {
                    go_to: Some("1-kanban-hub".to_owned()),
                    ..make_agent("kanban-hub-12", AgentStatus::Idle)
                },
                make_agent("kanban-hub-13", AgentStatus::Working),
                make_desk_agent("routine"),
                Agent {
                    go_to: Some("2-desk-1-02".to_owned()),
                    ..make_desk_agent("notes")
                },
            ],
            workspaces: [
                make_workspaces(&["w1", "w2", "w3"]),
                vec![Workspace {
                    workspace_id: "w4".to_owned(),
                    label: "desk".to_owned(),
                }],
            ]
            .concat(),
            tabs: BTreeMap::from([(
                "w4".to_owned(),
                vec![
                    "w4:t-board".to_owned(),
                    "w4:t-routine".to_owned(),
                    "w4:t-notes".to_owned(),
                ],
            )]),
            ..InMemoryHerdr::default()
        };
        let test_tools = TestTools::new();
        let tools = Tools {
            herdr: &herdr,
            ..test_tools.tools()
        };

        run(&tools);

        assert_eq!(
            *herdr.tagged_hubs.borrow(),
            [("w1:kanban-hub-13".to_owned(), "1-hub-1".to_owned())],
            "{case_name}"
        );
        assert_eq!(
            *herdr.go_to_writes.borrow(),
            [
                ("w1:auto-hub-1".to_owned(), None),
                ("w1:kanban-hub-12".to_owned(), None),
                ("w1:routine".to_owned(), Some("2-desk-1-01".to_owned())),
            ],
            "{case_name}"
        );
        assert_eq!(
            *herdr.desk_agents.borrow(),
            [("w4:p-board".to_owned(), "2-desk-1-00".to_owned())],
            "{case_name}"
        );
        assert_eq!(
            *herdr.marks.borrow(),
            [(
                "w1:demo-kb-002-review".to_owned(),
                vec![AgentStatus::Idle, AgentStatus::Done]
            )],
            "{case_name}"
        );
        assert_eq!(herdr.agent_filters.get(), 1, "{case_name}");
    }
}
