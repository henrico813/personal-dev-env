mod common;

use std::path::Path;

use hub::commands::transcript::run_transcript;
use hub::external::herdr::{Agent, AgentKind, AgentStatus};
use jiff::Timestamp;
use serde_json::{Value, json};

use common::{
    OpenCodeRow, TestTools, make_agent, write_opencode_db, write_opencode_subagent,
    write_opencode_title,
};

/// Returns `time`, such as `2026-12-01T10:00:00Z`, in milliseconds.
fn make_ms(time: &str) -> i64 {
    time.parse::<Timestamp>().unwrap().as_millisecond()
}

/// Runs `hub transcript` and parses the one line it prints.
fn read_transcript(test_tools: &TestTools, session: Option<&str>) -> Value {
    let outcome = run_transcript(&test_tools.tools(), session).unwrap();
    assert_eq!(outcome.lines.len(), 1);
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// session-review prices each reply by its model and tokens, finds
/// skill loads in tool output and sums subagents. A wrong field, a
/// tool's output left out or a subagent's replies on another subagent
/// would put wrong numbers in every OpenCode review.
#[test]
fn run_transcript_reads_opencode_session_and_subagents() {
    let test_tools = TestTools::new();
    let database = test_tools.build_opencode_path();
    let reply = json!({
        "model": { "providerID": "claude-code", "id": "claude-opus-5-5" },
        "tokens": { "input": 3, "output": 20, "reasoning": 5, "cache": { "read": 900, "write": 40 } },
        "content": [{
            "type": "tool",
            "name": "shell",
            "state": { "input": { "command": "ls" }, "content": [{ "type": "text", "text": "a.md" }] },
        }],
    });
    let make_row = |session, kind, data| OpenCodeRow {
        session,
        kind,
        updated_ms: 1_000,
        data,
    };
    write_opencode_db(
        &database,
        &[
            make_row("ses_main", "user", json!({ "text": "Fix the login" })),
            make_row("ses_main", "assistant", reply),
            make_row("ses_main", "idle", json!({ "outcome": "succeeded" })),
            make_row("ses_main", "compaction", json!({ "reason": "overflow" })),
            make_row("ses_sub", "assistant", json!({ "tokens": { "input": 7 } })),
        ],
    );
    write_opencode_title(&database, "ses_main", "Fix login");
    write_opencode_subagent(&database, "ses_sub", "ses_main");

    let transcript = read_transcript(&test_tools, Some("ses_main"));

    let tokens =
        json!({ "input": 3, "output": 20, "reasoning": 5, "cache_read": 900, "cache_write": 40 });
    let no_tokens =
        json!({ "input": 7, "output": 0, "reasoning": 0, "cache_read": 0, "cache_write": 0 });
    assert_eq!(
        transcript,
        json!({
            "program": "opencode",
            "session": "ses_main",
            "context_tokens": 943,
            "title": "Fix login",
            "entries": [
                { "kind": "user", "seq": 0, "at_ms": 1_000, "text": "Fix the login" },
                {
                    "kind": "reply", "seq": 1, "at_ms": 1_000,
                    "provider": "claude-code", "model": "claude-opus-5-5", "tokens": tokens,
                    "tools": [{ "name": "shell", "input": { "command": "ls" }, "output": "a.md" }],
                },
                { "kind": "compaction", "seq": 3, "at_ms": 1_000, "reason": "overflow" },
            ],
            "subagents": [{
                "id": "ses_sub",
                "title": null,
                "replies": [{ "provider": "?", "model": "?", "tokens": no_tokens }],
            }],
        })
    );
}

/// Pi sets no session variable for the commands its tools run, so a
/// review run inside a regent hub must find the hub's session through
/// Herdr's record of its pane. Pi saves a tool's output as a separate
/// message, which must join its call, or skill loads and carry are
/// missed.
#[test]
fn run_transcript_reads_pi_session_by_pane() {
    let mut test_tools = TestTools::new();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/pi/tools.jsonl");
    let session = sample.display().to_string();
    test_tools.herdr.agents = vec![Agent {
        kind: AgentKind::Pi,
        session_id: Some(session.clone()),
        ..make_agent("demo-hub", AgentStatus::Working)
    }];
    test_tools.own_pane = Some("w1:demo-hub".to_owned());

    let transcript = read_transcript(&test_tools, None);

    let tokens =
        json!({ "input": 12, "output": 30, "reasoning": 0, "cache_read": 400, "cache_write": 50 });
    assert_eq!(
        transcript,
        json!({
            "program": "pi",
            "session": session,
            "context_tokens": null,
            "title": "demo-hub",
            "entries": [
                {
                    "kind": "user", "seq": 2, "at_ms": make_ms("2026-12-01T10:00:01Z"),
                    "text": "Read the handoff",
                },
                {
                    "kind": "reply", "seq": 3, "at_ms": make_ms("2026-12-01T10:00:05Z"),
                    "provider": "claude-bridge", "model": "claude-sonnet-5-5", "tokens": tokens,
                    "tools": [{ "name": "bash", "input": { "command": "ls" }, "output": "notes.md" }],
                },
                {
                    "kind": "compaction", "seq": 6, "at_ms": make_ms("2026-12-01T10:01:00Z"),
                    "reason": null,
                },
            ],
            "subagents": [],
        })
    );
}
