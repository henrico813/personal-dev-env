//! Tests `hub away` and `hub back` with the away files in
//! `tests/samples`. The samples pin down the format of `away.json`, which
//! the pde-away plugin for OpenCode reads too.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use hub::commands::away::{run_away, run_back};
use hub::external::cards::{CardNote, OpenItem, Stage};
use hub::external::herdr::AgentStatus;
use jiff::Zoned;
use serde_json::Value;

use common::{TestTools, make_agent, make_time, make_time_1830};

/// The clock when the user goes away in the samples.
fn make_time_1751() -> Zoned {
    make_time("2026-12-14T17:51:00+00:00[+00:00]")
}

/// The test's `away.json`, in its own state folder.
fn build_away_path(test_tools: &TestTools) -> PathBuf {
    test_tools.state_folder().join("away.json")
}

/// Reads a JSON file, such as the test's `away.json`.
fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The saved file must equal the sample, since the pde-away plugin
/// reads that format. A changed field name would leave the plugin
/// blind to the state.
#[test]
fn run_away_saves_state_matching_sample() {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-308", AgentStatus::Working));
    test_tools.own_pane = Some("w1:kanban-hub-308".to_owned());
    test_tools.save_away_sample("away-here.json");

    let outcome = run_away(&test_tools.tools(), &make_time_1751()).unwrap();

    assert_eq!(outcome.lines, ["Away since 17:51."]);
    let sample: Value = serde_json::from_str(include_str!("samples/away.json")).unwrap();
    assert_eq!(read_json(&build_away_path(&test_tools)), sample);
}

/// A hub that forgot it ran `hub away`, as after its context was
/// summarized, must not move the start of the period.
#[test]
fn run_away_twice_keeps_first_since() {
    let test_tools = TestTools::new();
    test_tools.save_away_sample("away.json");
    let before = fs::read(build_away_path(&test_tools)).unwrap();

    let outcome = run_away(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines, ["Already away since 17:51."]);
    assert_eq!(fs::read(build_away_path(&test_tools)).unwrap(), before);
}

/// Returns open question Q`number` with choices A and B, `head` right
/// under its title and `recommended` as its `Recommended:` line.
fn make_question(number: u32, title: &str, head: &[&str], recommended: &str) -> OpenItem {
    let mut lines: Vec<String> = head.iter().map(|line| (*line).to_owned()).collect();
    lines.extend(["Which one?", "- A. Yes.", "- B. No."].map(str::to_owned));
    lines.push(format!("Recommended: {recommended}"));
    lines.push("If no reply: B.".to_owned());
    OpenItem {
        number,
        asked: Some("2026-12-14".parse().unwrap()),
        text: title.to_owned(),
        lines,
    }
}

/// A question asked while the user was here still waits after
/// `hub away`, until the hub turns it into a pick. So `hub away` lists
/// each question with one recommended choice. It leaves out a held
/// pick, which went ahead already, and a question whose `Recommended:`
/// line names no choice, which cannot be a pick. It also leaves out a
/// question asked with `hub ask --wait`, whose `Held:` line says the
/// user decides it. Listing that one would invite a hub to merge
/// without the user's word.
#[test]
fn run_away_lists_questions_with_one_recommendation() {
    let mut test_tools = TestTools::new();
    let key = "DEMO-KB-007".to_owned();
    test_tools.cards.stages.insert(key.clone(), Stage::Active);
    let open_questions = vec![
        make_question(3, "Deploy tonight?", &[], "A, since you test then."),
        make_question(4, "Where does it go?", &[], "A separate card"),
        make_question(5, "Drop old logs?", &["Pick: A", "Held: data-shape"], "A."),
        make_question(6, "Merge the fix?", &["Held: merge"], "A."),
    ];
    let note = CardNote {
        stage: Some(Stage::Active),
        open_questions,
        ..CardNote::default()
    };
    test_tools.cards.card_notes.insert(key, note);

    let outcome = run_away(&test_tools.tools(), &make_time_1751()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "Away since 17:51.",
            "Questions that can go on as picks:",
            "- DEMO-KB-007 Q3 Deploy tonight? (pick A)",
            "For each one that need not wait, run",
            "hub picks add KEY Q<n>."
        ]
    );
}

/// On return the user reads the picks that went ahead without them,
/// and the newest ended period must stand first.
#[test]
fn run_back_ends_period_and_prints_picks() {
    let test_tools = TestTools::new();
    test_tools.save_away_sample("away.json");

    let outcome = run_back(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines, ["No pick went ahead without you."]);
    let saved = read_json(&build_away_path(&test_tools));
    assert_eq!(saved["since"], Value::Null);
    assert_eq!(saved["periods"][0]["from"], "2026-12-14T17:51:00+00:00");
    assert_eq!(saved["periods"][0]["to"], "2026-12-14T18:30:00+00:00");
    assert_eq!(saved["periods"][1]["from"], "2026-12-13T12:10:00+00:00");
}

/// The first front hub's row is where the user sees that they are
/// away, so `hub away` must put the word `away` there and `hub back`
/// take it off.
#[test]
fn run_away_and_back_set_hub_row() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("kanban-hub-7", AgentStatus::Idle)];

    run_away(&test_tools.tools(), &make_time_1751()).unwrap();
    let away_panes_after_away = test_tools.herdr.away_panes.borrow().clone();
    run_back(&test_tools.tools(), &make_time_1830()).unwrap();

    let hub_pane = "w1:kanban-hub-7";
    assert_eq!(away_panes_after_away, [hub_pane]);
    assert_eq!(*test_tools.herdr.away_panes.borrow(), [hub_pane]);
    assert_eq!(
        *test_tools.herdr.waiting_counts.borrow(),
        [(hub_pane.to_owned(), 0), (hub_pane.to_owned(), 0)]
    );
}

/// The sidebar count is the number of waits `hub waiting` lists. A
/// count of the card questions alone would drop a blocked pane from
/// it each time the user leaves or comes back.
#[test]
fn run_away_sets_wait_list_count() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-7", AgentStatus::Idle),
        make_agent("docs-fix", AgentStatus::Blocked),
    ];

    run_away(&test_tools.tools(), &make_time_1751()).unwrap();

    assert_eq!(
        *test_tools.herdr.waiting_counts.borrow(),
        [("w1:kanban-hub-7".to_owned(), 1)]
    );
}
