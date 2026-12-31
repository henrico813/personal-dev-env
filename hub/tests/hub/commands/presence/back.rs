//! Tests of `hub back`.

use hub::presence::run_back;
use serde_json::Value;

use crate::commands::presence::{build_away_path, read_json};
use crate::common::{TestTools, make_time_1830};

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
