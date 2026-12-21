//! Tests `hub away` and `hub back` with the away files in
//! `tests/samples`, which the away plugin's tests read too.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use hub::commands::away::{run_away, run_back};
use hub::external::herdr::{AgentStatus, HerdrError};
use jiff::Zoned;
use serde_json::Value;

use common::{TestTools, make_agent, make_time, make_time_1830};

/// The clock when the user goes away in the samples.
fn make_time_1751() -> Zoned {
    make_time("2026-12-14T17:51:00-05:00[-05:00]")
}

/// The path of the sample `name` in `tests/samples`.
fn find_sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/samples")
        .join(name)
}

/// The test's `away.json`, in its own state folder.
fn find_away_file(test_tools: &TestTools) -> PathBuf {
    test_tools.state_folder().join("away.json")
}

/// Reads a JSON file, such as `away.json` or a sample.
fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The away plugin's tests read the same sample, so `hub` and the
/// plugin cannot drift apart on the file's format unnoticed.
#[test]
fn run_away_saves_state_sample_shows() {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-308", AgentStatus::Working));
    test_tools.own_pane = Some("w1:kanban-hub-308".to_owned());
    fs::copy(find_sample("away-here.json"), find_away_file(&test_tools)).unwrap();

    let outcome = run_away(&test_tools.tools(), &make_time_1751()).unwrap();

    assert_eq!(outcome.lines, ["Away since 17:51."]);
    assert_eq!(
        read_json(&find_away_file(&test_tools)),
        read_json(&find_sample("away.json"))
    );
}

/// A hub that runs `hub away` again after a compaction must not move
/// the start of the period.
#[test]
fn run_away_twice_keeps_first_since() {
    let test_tools = TestTools::new();
    fs::copy(find_sample("away.json"), find_away_file(&test_tools)).unwrap();
    let before = fs::read(find_away_file(&test_tools)).unwrap();

    let outcome = run_away(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines, ["Already away since 17:51."]);
    assert_eq!(fs::read(find_away_file(&test_tools)).unwrap(), before);
}

/// A broken file must not stop the user from going away, and the
/// user must hear that the earlier periods are gone.
#[test]
fn run_away_replaces_unreadable_file_with_notice() {
    let test_tools = TestTools::new();
    fs::write(find_away_file(&test_tools), "{").unwrap();

    let outcome = run_away(&test_tools.tools(), &make_time_1751()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "Away since 17:51.",
            "away.json could not be read and was replaced; its earlier periods are lost.",
        ]
    );
    let saved = read_json(&find_away_file(&test_tools));
    assert_eq!(saved["since"], "2026-12-14T17:51:00-05:00");
}

/// On return the user reads the picks that went ahead without them,
/// and the newest ended period must stand first.
#[test]
fn run_back_ends_period_and_prints_picks() {
    let test_tools = TestTools::new();
    fs::copy(find_sample("away.json"), find_away_file(&test_tools)).unwrap();

    let outcome = run_back(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines, ["No pick went ahead without you."]);
    let saved = read_json(&find_away_file(&test_tools));
    assert_eq!(saved["since"], Value::Null);
    assert_eq!(saved["periods"][0]["from"], "2026-12-14T17:51:00-05:00");
    assert_eq!(saved["periods"][0]["to"], "2026-12-14T18:30:00-05:00");
    assert_eq!(saved["periods"][1]["from"], "2026-12-13T12:10:00-05:00");
}

/// A broken file counts as here. `hub back` must then leave it as it
/// is, so a later `hub away` can still say the periods are lost.
#[test]
fn run_back_while_here_writes_nothing() {
    let sample = fs::read_to_string(find_sample("away-here.json")).unwrap();
    let cases = [("here", sample.as_str()), ("unreadable", "{")];

    for (case_name, text) in cases {
        let test_tools = TestTools::new();
        fs::write(find_away_file(&test_tools), text).unwrap();

        let outcome = run_back(&test_tools.tools(), &make_time_1830()).unwrap();

        assert_eq!(outcome.lines, ["The user is here."], "{case_name}");
        assert_eq!(
            fs::read_to_string(find_away_file(&test_tools)).unwrap(),
            text,
            "{case_name}"
        );
    }
}

/// On a PC where no hub has made the state folder yet, the user must
/// still be able to go away and come back.
#[test]
fn run_away_and_back_create_missing_folder() {
    let test_tools = TestTools::new();
    fs::remove_dir_all(test_tools.state_folder()).unwrap();
    let back = run_back(&test_tools.tools(), &make_time_1751()).unwrap();
    fs::remove_dir_all(test_tools.state_folder()).unwrap();

    let away = run_away(&test_tools.tools(), &make_time_1751()).unwrap();

    assert_eq!(back.lines, ["The user is here."]);
    assert_eq!(away.lines, ["Away since 17:51."]);
}

/// The first front hub's row is where the user sees on the phone that
/// they are away, so `hub away` must put the word there and `hub back`
/// take it off.
#[test]
fn run_away_and_back_set_hub_row() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("kanban-hub-7", AgentStatus::Idle)];

    run_away(&test_tools.tools(), &make_time_1751()).unwrap();
    run_back(&test_tools.tools(), &make_time_1830()).unwrap();

    let hub_pane = "w1:kanban-hub-7".to_owned();
    assert_eq!(
        *test_tools.herdr.waiting_counts.borrow(),
        [(hub_pane.clone(), 0), (hub_pane.clone(), 0)]
    );
    assert_eq!(*test_tools.herdr.away_panes.borrow(), [hub_pane]);
}

/// A failed sidebar write must not undo the saved state, and the user
/// must read why the row lacks the word.
#[test]
fn run_away_saves_when_sidebar_write_fails() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("kanban-hub-7", AgentStatus::Idle)];
    test_tools.herdr.fail_next(
        "show_waiting_count",
        HerdrError::Failed("socket gone".to_owned()),
    );

    let outcome = run_away(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines[0], "Away since 18:30.");
    assert!(
        outcome.lines[1].starts_with("Sidebar not set: "),
        "{:?}",
        outcome.lines
    );
    let saved = read_json(&find_away_file(&test_tools));
    assert_eq!(saved["since"], "2026-12-14T18:30:00-05:00");
}
