//! Tests of the work in `src/board/mod.rs`.

use std::fs;

use hub::board::{read_start_model, start_confirmed_card};
use jiff::tz::TimeZone;

use crate::common::read_script_calls;
use crate::sessions::{ROUTED_MODEL, assert_board_unchanged, make_start_tools};

/// On the board, s only reads the model a start would use, and the
/// user confirms with Enter later. A read that moved the card, wrote
/// its handoff or opened a worker would start a card on a key the
/// user pressed to look.
#[test]
fn read_start_model_starts_nothing() {
    let test_tools = make_start_tools();
    let runs = [test_tools.run_path()];
    let key = "DEMO-1".parse().unwrap();

    let plan = read_start_model(&test_tools.tools(), &TimeZone::UTC, &runs, &key).unwrap();

    assert_eq!(plan.model, ROUTED_MODEL);
    let handoffs = test_tools.state_folder().join("handoffs");
    assert!(!handoffs.exists());
    assert_board_unchanged(&test_tools, "board-s");
}

/// During an auto run the user's hub and the auto hub both run, and
/// the board lists both runs. A start from the board must go to the
/// user's hub, and with only auto runs it must say so and ask the
/// routing script nothing. A worker started in an auto run reports to
/// a hub the user is not watching.
#[test]
fn read_start_model_skips_auto_runs() {
    let test_tools = make_start_tools();
    let own_run = test_tools.run_path();
    let auto_run = test_tools.path().join("auto-run");
    fs::create_dir(&auto_run).unwrap();
    fs::write(auto_run.join("approved.md"), "# Auto run 7\n").unwrap();
    let both_runs = [auto_run.clone(), own_run.clone()];
    let key = "DEMO-1".parse().unwrap();
    let tools = test_tools.tools();
    let route = test_tools.path().join("route");

    let only_auto = read_start_model(&tools, &TimeZone::UTC, &[auto_run], &key);
    let calls_after_only_auto = read_script_calls(&route);
    let plan = read_start_model(&tools, &TimeZone::UTC, &both_runs, &key).unwrap();

    assert_eq!(
        only_auto.unwrap_err(),
        "only auto runs running; use hub start --run DIR"
    );
    assert!(calls_after_only_auto.is_empty());
    assert_eq!(plan.run, own_run);
}

/// Enter on the board's start dialog starts the card on the model the
/// dialog showed. A dry run there leaves the card in todo, and a model
/// routed again can differ from the one the user confirmed.
#[test]
fn start_confirmed_card_starts_on_shown_model() {
    let test_tools = make_start_tools();
    let run = test_tools.run_path();
    let key = "DEMO-1".parse().unwrap();
    let shown_model = "other/model#low".to_owned();

    let lines = start_confirmed_card(&test_tools.tools(), &TimeZone::UTC, &run, &key, shown_model);

    let started = test_tools.herdr.started.borrow();
    assert_eq!(started.len(), 1, "got {lines:?}");
    assert_eq!(started[0].args[..2], ["--model", "other/model#low"]);
    let calls = read_script_calls(&test_tools.path().join("route"));
    assert!(calls.is_empty());
}
