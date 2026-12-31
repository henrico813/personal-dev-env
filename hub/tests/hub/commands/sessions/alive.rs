//! Tests of `hub alive`.

use hub::external::programs::SessionRef;
use hub::sessions::liveness::run_alive;
use serde_json::json;

use crate::common::{OpenCodeRow, TestTools, make_opencode_session, make_time, write_opencode_db};

/// The hub reads this line to tell the user whether a session still
/// works. The newest row decides the time, and the last tool comes
/// from the newest step that called one, even when newer rows called
/// none.
#[test]
fn run_alive_prints_time_and_last_tool() {
    let test_tools = TestTools::new();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    let now_ms = now.timestamp().as_millisecond();
    write_opencode_db(
        &test_tools.build_opencode_path(),
        &[
            OpenCodeRow {
                session: "ses_a",
                kind: "assistant",
                updated_ms: now_ms - 20 * 60 * 1000,
                data: json!({"content": [{"type": "tool", "name": "shell"}]}),
            },
            OpenCodeRow {
                session: "ses_a",
                kind: "user",
                updated_ms: now_ms - 30 * 1000,
                data: json!({}),
            },
        ],
    );

    let outcome = run_alive(&test_tools.tools(), &make_opencode_session("ses_a"), &now).unwrap();

    assert_eq!(
        outcome.lines,
        ["2 messages, newest 22:13:30, last tool shell, working"]
    );
}

/// A mistyped session ID must not read as a stopped session, or the
/// hub would tell the user a working session died.
#[test]
fn run_alive_unknown_session_fails() {
    let test_tools = TestTools::new();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    write_opencode_db(
        &test_tools.build_opencode_path(),
        &[OpenCodeRow {
            session: "ses_a",
            kind: "user",
            updated_ms: 1,
            data: json!({}),
        }],
    );

    let session = SessionRef::from_typed_id("ses_b").unwrap();

    let error = run_alive(&test_tools.tools(), &session, &now).unwrap_err();

    assert_eq!(
        error.to_string(),
        "no OpenCode session ses_b on this machine"
    );
}

/// The hub cannot read a Pi session's activity yet. A Pi session file
/// must get that refusal with exit 3, as other work not done does.
/// Read as OpenCode's, it would print `no OpenCode session`, which
/// looks like a dead session.
#[test]
fn run_alive_refuses_pi_session() {
    let test_tools = TestTools::new();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    let session = SessionRef::from_typed_id(
        "/tmp/pi/sessions/--tmp-demo--/2026-12-01T10-00-00-000Z_0a1b.jsonl",
    )
    .unwrap();

    let error = run_alive(&test_tools.tools(), &session, &now).unwrap_err();

    assert_eq!(
        error.to_string(),
        "hub cannot read the activity of a Pi session yet"
    );
    assert_eq!(error.exit_code(), 3);
}
