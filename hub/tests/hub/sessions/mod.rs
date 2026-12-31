//! Lists the test files of the sessions work files, and holds the
//! helpers that tests in more than one file share.

mod closing;

use std::fs;

use hub::external::cards::{CardNote, Stage};
use hub::external::herdr::{Agent, AgentStatus, Workspace};
use serde_json::json;

use crate::common::{ListedFacts, TestTools, make_agent, read_events};

/// The model the stand-in routing script prints.
pub const ROUTED_MODEL: &str = "demo/model#high";

/// The folder the row of the project `Demo` names as its `repo`. It is
/// this crate's own folder, which exists wherever the tests run and is
/// the same for two `TestTools`, whose own folders differ.
pub const REPO: &str = env!("CARGO_MANIFEST_DIR");

/// A hub `demo-hub` in workspace `w1`, the ready todo card DEMO-1 of
/// the project `Demo`, the card DEMO-2 in progress and the card DEMO-3
/// done. The projects file maps `Demo` to `REPO`, and the routing
/// script `route` prints `ROUTED_MODEL` in the real script's shape.
pub fn make_start_tools() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("demo-hub", AgentStatus::Working)];
    test_tools.own_pane = Some("w1:demo-hub".to_owned());
    test_tools.herdr.workspaces = vec![Workspace {
        workspace_id: "w1".to_owned(),
        label: "demo".to_owned(),
    }];
    let ready = ListedFacts {
        first_criterion: "A failed upload retries.".to_owned(),
        depends_on: Vec::new(),
    };
    add_card(&mut test_tools, "DEMO-1", Stage::Todo, ready);
    add_card(
        &mut test_tools,
        "DEMO-2",
        Stage::Active,
        ListedFacts::default(),
    );
    add_card(
        &mut test_tools,
        "DEMO-3",
        Stage::Done,
        ListedFacts::default(),
    );
    write_project_row(&test_tools, REPO);
    let routed = json!({"model": ROUTED_MODEL, "effort": "high", "run_id": "rt-7f3a2c"});
    test_tools.write_script("route", &format!("{routed}\n"), "", 0);
    test_tools
}

/// Writes the projects file with the row of the project `Demo`, which
/// holds each of a row's four fields and names `repo` as its folder.
pub fn write_project_row(test_tools: &TestTools, repo: &str) {
    let row = format!(
        "[project.Demo]\n\
         repo = '{repo}'\n\
         default_branch = \"main\"\n\
         extra_instructions = \"Run make check before each commit.\"\n\
         goals = [\"/srv/demo-docs/roadmap.md\"]\n"
    );
    fs::write(&test_tools.projects_file, row).unwrap();
}

/// Puts the card `key` of the project `Demo` on the board in `stage`,
/// with `facts` as what `card list` says of its criteria and
/// `depends_on`.
pub fn add_card(test_tools: &mut TestTools, key: &str, stage: Stage, facts: ListedFacts) {
    let note = CardNote {
        title: "Retry failed uploads".to_owned(),
        project: "Demo".to_owned(),
        plans: vec!["DEMO-12 Retry uploads".to_owned()],
        context: "- Uploads fail on a slow link.".to_owned(),
        acceptance_criteria: "- [ ] A failed upload retries.".to_owned(),
        decisions: "- Retry three times.".to_owned(),
        ..CardNote::default()
    };
    test_tools.cards.stages.insert(key.to_owned(), stage);
    test_tools.cards.listed_facts.insert(key.to_owned(), facts);
    test_tools.cards.card_notes.insert(key.to_owned(), note);
}

/// Fails when a card moved, a worker started or the run's log gained a
/// line. `case_name` goes into each failure's message.
pub fn assert_board_unchanged(test_tools: &TestTools, case_name: &str) {
    let moves = test_tools.cards.moves.borrow();
    assert!(moves.is_empty(), "{case_name}: moved {moves:?}");
    let started = test_tools.herdr.started.borrow();
    assert!(started.is_empty(), "{case_name}: started a worker");
    let events = read_events(&test_tools.run_path());
    assert!(events.is_empty(), "{case_name}: logged {events:?}");
}

/// Adds an idle worker whose report was read, on a card at `stage`,
/// working from a folder outside any repository, so git finds nothing
/// unsaved.
pub fn add_finished_worker(test_tools: &mut TestTools, name: &str, key: &str, stage: Stage) {
    let folder = test_tools.path().to_owned();
    test_tools.herdr.agents.push(Agent {
        session_id: Some(format!("ses_{name}")),
        folders: vec![folder],
        ..make_agent(name, AgentStatus::Idle)
    });
    test_tools.cards.stages.insert(key.to_owned(), stage);
    test_tools
        .cards
        .card_notes
        .insert(key.to_owned(), CardNote::default());
    let archive = format!("report-{name}.2214.read");
    fs::write(test_tools.run_path().join(archive), "PR opened.\n").unwrap();
}
