//! Tests of `hub restore`.

use std::fs;

use hub::external::herdr::{Agent, AgentStatus, Workspace};
use hub::layout::sidebar::run_restore;
use hub::shared::Tools;

use crate::common::{InMemoryHerdr, TestTools, make_agent, run_hub_next};

/// A Herdr in the state its restart leaves, with a kanban hub that
/// lost its tag, a worker, and a desk in `w4` whose board pane no
/// longer shows as the desk agent.
fn make_restarted_herdr() -> InMemoryHerdr {
    InMemoryHerdr {
        agents: vec![
            make_agent("kanban-hub-13", AgentStatus::Idle),
            make_agent("demo-kb-001-impl", AgentStatus::Idle),
        ],
        workspaces: vec![
            Workspace {
                workspace_id: "w1".to_owned(),
                label: "kanban".to_owned(),
            },
            Workspace {
                workspace_id: "w4".to_owned(),
                label: "desk".to_owned(),
            },
        ],
        ..InMemoryHerdr::default()
    }
}

/// Herdr runs this when it starts, after a restart dropped every
/// tag, the desk row and the filter. A hub or desk left out stays
/// missing from the top of the user's list until someone acts.
#[test]
fn run_restore_restores_hubs_and_desk() {
    let herdr = make_restarted_herdr();
    let test_tools = TestTools::new();
    let tools = Tools {
        herdr: &herdr,
        ..test_tools.tools()
    };

    let outcome = run_restore(&tools, false).unwrap();

    assert_eq!(outcome.lines, ["changed: kanban-hub-13 desk"]);
    assert_eq!(
        *herdr.tagged_hubs.borrow(),
        [("w1:kanban-hub-13".to_owned(), "1-hub-1".to_owned())]
    );
    assert_eq!(
        *herdr.desk_agents.borrow(),
        [("w4:p-board".to_owned(), "2-desk-1-00".to_owned())]
    );
    assert_eq!(herdr.agent_filters.get(), 1);
}

/// The front hub is the one that last ran `hub next` in a run of
/// the user's own, even when Herdr lists it with no name and an
/// older named hub of the same kind stays open. An auto run's hub,
/// also with no name, that ran `hub next` later must not take its
/// place, or the user's main hub drops below the desk.
#[test]
fn run_restore_takes_recorded_front_hub() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        Agent {
            session_id: Some("ses_old".to_owned()),
            go_to: Some("1-hub-1".to_owned()),
            ..make_agent("kanban-hub-29", AgentStatus::Idle)
        },
        Agent {
            name: String::new(),
            pane_id: "w2:p1".to_owned(),
            session_id: Some("ses_front".to_owned()),
            ..make_agent("", AgentStatus::Working)
        },
        Agent {
            name: String::new(),
            pane_id: "w3:p1".to_owned(),
            session_id: Some("ses_auto".to_owned()),
            ..make_agent("", AgentStatus::Working)
        },
    ];
    run_hub_next(&mut test_tools, "kanban", "ses_front");
    let auto_run = run_hub_next(&mut test_tools, "auto", "ses_auto");
    fs::write(auto_run.path().join("approved.md"), "Approved: run 2\n").unwrap();

    run_restore(&test_tools.tools(), false).unwrap();

    assert_eq!(
        *test_tools.herdr.tagged_hubs.borrow(),
        [("w2:p1".to_owned(), "1-hub-1".to_owned())]
    );
    assert_eq!(
        *test_tools.herdr.go_to_writes.borrow(),
        [("w1:kanban-hub-29".to_owned(), None)]
    );
}

/// A run folder from before `hub` saved programs has a
/// `.recorded-hub.json` with no `program`. Its hub must still be
/// found, or the user's main hub drops below the desk after an
/// update.
#[test]
fn run_restore_reads_record_without_program() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![Agent {
        name: String::new(),
        pane_id: "w2:p1".to_owned(),
        session_id: Some("ses_front".to_owned()),
        ..make_agent("", AgentStatus::Working)
    }];
    let run = test_tools.path().join("herdr-hub.old");
    fs::create_dir(&run).unwrap();
    let record = r#"{"session_id":"ses_front","pane_id":"w2:p1"}"#;
    fs::write(run.join(".recorded-hub.json"), record).unwrap();

    run_restore(&test_tools.tools(), false).unwrap();

    assert_eq!(
        *test_tools.herdr.tagged_hubs.borrow(),
        [("w2:p1".to_owned(), "1-hub-1".to_owned())]
    );
}

/// The user can run a second hub of their own beside the main one.
/// Each must keep a row at the top, the older run's first however
/// the two take turns running `hub next`, or one hub drops out of
/// the user's list.
#[test]
fn run_restore_tags_each_runs_hub() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        Agent {
            session_id: Some("ses_main".to_owned()),
            ..make_agent("kanban-hub-7", AgentStatus::Working)
        },
        Agent {
            session_id: Some("ses_side".to_owned()),
            ..make_agent("side-hub-3", AgentStatus::Idle)
        },
    ];
    run_hub_next(&mut test_tools, "main", "ses_main");
    run_hub_next(&mut test_tools, "side", "ses_side");

    run_restore(&test_tools.tools(), false).unwrap();

    assert_eq!(
        *test_tools.herdr.tagged_hubs.borrow(),
        [
            ("w1:kanban-hub-7".to_owned(), "1-hub-1".to_owned()),
            ("w1:side-hub-3".to_owned(), "1-hub-1-01".to_owned()),
        ]
    );
}

/// A worker may loop on `hub next` in a run folder of its own, as
/// a quiet-hours script does. It must not take the front hub's row
/// from the hub the user works with.
#[test]
fn run_restore_skips_recorded_worker() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-29", AgentStatus::Idle),
        Agent {
            session_id: Some("ses_worker".to_owned()),
            ..make_agent("demo-kb-172-quiet-2", AgentStatus::Working)
        },
    ];
    run_hub_next(&mut test_tools, "quiet", "ses_worker");

    run_restore(&test_tools.tools(), false).unwrap();

    assert_eq!(
        *test_tools.herdr.tagged_hubs.borrow(),
        [("w1:kanban-hub-29".to_owned(), "1-hub-1".to_owned())]
    );
}

/// Herdr restores the desk with a new shell, so the board must
/// start there again. When the shell runs a program, such as an
/// editor, typing `hub board` would land in that program.
#[test]
fn run_restore_starts_board_when_quiet() {
    let cases = [
        ("quiet-shell", true, vec![("w4:p-board", "hub board")]),
        ("program-in-front", false, vec![]),
    ];

    for (case_name, quiet, expected_runs) in cases {
        let mut herdr = make_restarted_herdr();
        let board = vec!["w4:p-board".to_owned()];
        if quiet {
            herdr.quiet_shells = board;
        } else {
            herdr.program_in_front = board;
        }
        let test_tools = TestTools::new();
        let tools = Tools {
            herdr: &herdr,
            ..test_tools.tools()
        };

        run_restore(&tools, true).unwrap();

        let expected: Vec<(String, String)> = expected_runs
            .into_iter()
            .map(|(pane, command)| (pane.to_owned(), command.to_owned()))
            .collect();
        assert_eq!(*herdr.ran_in_panes.borrow(), expected, "{case_name}");
    }
}
