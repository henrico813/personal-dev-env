mod common;

use std::fs;

use hub::commands::usage::run_usage;
use jiff::Timestamp;
use jiff::tz::{self, TimeZone};
use serde_json::{Value, json};

use common::{OpenCodeRow, TestTools, write_opencode_db, write_opencode_title};

/// The day review sums one local day's cost across every program. A
/// step from just before or after local midnight counted on the wrong
/// day shifts cost between days, and a program left out hides its
/// cost. The zone is five hours behind UTC, so local midnight differs
/// from UTC midnight.
#[test]
fn run_usage_lists_steps_by_local_day() {
    let test_tools = TestTools::new();
    let make_step = |session, time: &str| OpenCodeRow {
        session,
        kind: "assistant",
        updated_ms: time.parse::<Timestamp>().unwrap().as_millisecond(),
        data: json!({ "tokens": { "input": 10 } }),
    };
    let database = test_tools.build_opencode_path();
    write_opencode_db(
        &database,
        &[
            make_step("ses_main", "2026-12-16T04:59:59Z"),
            make_step("ses_main", "2026-12-16T05:00:00Z"),
            make_step("ses_main", "2026-12-17T05:00:00Z"),
        ],
    );
    write_opencode_title(&database, "ses_main", "Fix login");
    let folder = test_tools.build_pi_sessions_path().join("--srv-demo--");
    fs::create_dir_all(&folder).unwrap();
    let pi_session = folder.join("2026-12-16T15-00-00-000Z_0a1b.jsonl");
    let message = json!({
        "role": "assistant",
        "provider": "claude-bridge",
        "model": "claude-sonnet-5-5",
        "usage": { "input": 5 },
    });
    let reply =
        json!({ "type": "message", "timestamp": "2026-12-16T17:00:00Z", "message": message });
    fs::write(&pi_session, format!("{reply}\n")).unwrap();

    let outcome = run_usage(
        &test_tools.tools(),
        "2026-12-16".parse().unwrap(),
        &TimeZone::fixed(tz::offset(-5)),
    )
    .unwrap();

    let steps: Vec<(Value, Value)> = outcome
        .lines
        .iter()
        .map(|line| {
            let step: Value = serde_json::from_str(line).unwrap();
            (step["session"].clone(), step["title"].clone())
        })
        .collect();
    assert_eq!(
        steps,
        [
            (json!("ses_main"), json!("Fix login")),
            (json!(pi_session.display().to_string()), Value::Null),
        ]
    );
    let pi_step: Value = serde_json::from_str(&outcome.lines[1]).unwrap();
    assert_eq!(
        pi_step,
        json!({
            "session": pi_session.display().to_string(),
            "title": null,
            "at_ms": 1_797_440_400_000_i64,
            "provider": "claude-bridge",
            "model": "claude-sonnet-5-5",
            "tokens": {
                "input": 5,
                "output": 0,
                "reasoning": 0,
                "cache_read": 0,
                "cache_write": 0,
            },
        })
    );
}
