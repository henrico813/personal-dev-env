//! Tests of `hub usage`.

use std::fs;

use hub::history::model_steps::run_usage;
use jiff::Timestamp;
use jiff::tz::{self, TimeZone};
use serde_json::{Value, json};

use crate::common::{
    OpenCodeRow, TestTools, write_opencode_db, write_opencode_fork, write_opencode_title,
};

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
            "program": "pi",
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

/// Runs `hub usage` for 2026-12-16 in UTC and returns each line's
/// session and time.
fn list_day_steps(test_tools: &TestTools) -> Vec<(String, String)> {
    let outcome = run_usage(
        &test_tools.tools(),
        "2026-12-16".parse().unwrap(),
        &TimeZone::UTC,
    )
    .unwrap();
    outcome
        .lines
        .iter()
        .map(|line| {
            let step: Value = serde_json::from_str(line).unwrap();
            let at = Timestamp::from_millisecond(step["at_ms"].as_i64().unwrap()).unwrap();
            (step["session"].as_str().unwrap().to_owned(), at.to_string())
        })
        .collect()
}

/// A fork starts with copies of its parent's replies, which keep their
/// old times. Counting the copies would charge the day for the same
/// replies twice, in OpenCode and in Pi.
#[test]
fn run_usage_skips_replies_copied_into_forks() {
    let test_tools = TestTools::new();
    let make_ms = |time: &str| time.parse::<Timestamp>().unwrap().as_millisecond();
    let make_step = |session, time| OpenCodeRow {
        session,
        kind: "assistant",
        updated_ms: make_ms(time),
        data: json!({ "tokens": { "input": 10 } }),
    };
    let database = test_tools.build_opencode_path();
    write_opencode_db(
        &database,
        &[
            make_step("ses_main", "2026-12-16T09:00:00Z"),
            make_step("ses_fork", "2026-12-16T09:00:00Z"),
            make_step("ses_fork", "2026-12-16T11:00:00Z"),
        ],
    );
    write_opencode_fork(
        &database,
        "ses_fork",
        "ses_main",
        make_ms("2026-12-16T10:00:00Z"),
    );
    let folder = test_tools.build_pi_sessions_path().join("--srv-demo--");
    fs::create_dir_all(&folder).unwrap();
    let pi_fork = folder.join("2026-12-16T10-00-00-000Z_0a1b.jsonl");
    let header = json!({
        "type": "session",
        "timestamp": "2026-12-16T10:00:00Z",
        "parentSession": folder.join("2026-12-16T08-00-00-000Z_9f8e.jsonl"),
    });
    let make_reply = |time| {
        let message = json!({ "role": "assistant", "usage": { "input": 5 } });
        json!({ "type": "message", "timestamp": time, "message": message })
    };
    let copied = make_reply("2026-12-16T09:00:00Z");
    let new = make_reply("2026-12-16T11:00:00Z");
    fs::write(&pi_fork, format!("{header}\n{copied}\n{new}\n")).unwrap();

    let steps = list_day_steps(&test_tools);

    let pi_fork = pi_fork.display().to_string();
    assert_eq!(
        steps,
        [
            ("ses_main".to_owned(), "2026-12-16T09:00:00Z".to_owned()),
            ("ses_fork".to_owned(), "2026-12-16T11:00:00Z".to_owned()),
            (pi_fork, "2026-12-16T11:00:00Z".to_owned()),
        ]
    );
}
