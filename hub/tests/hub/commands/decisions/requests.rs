//! Tests of `hub requests`.

use std::fs;
use std::path::{Path, PathBuf};

use hub::decisions::request_files::run_requests;
use hub::external::herdr::{Agent, AgentStatus};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::common::{TestTools, make_agent};

const NOW: &str = "2026-11-16T10:00:00Z";

/// Test tools with two running agents, demo-kb-007-impl matched by pane
/// and demo-kb-008-impl by session ID `ses_008`, and an empty
/// approval request folder.
fn make_tools_with_live_agents() -> (TestTools, PathBuf) {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("demo-kb-007-impl", AgentStatus::Idle),
        Agent {
            session_id: Some("ses_008".to_owned()),
            ..make_agent("demo-kb-008-impl", AgentStatus::Idle)
        },
    ];
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    (test_tools, requests)
}

/// A saved request to merge number 20 in demo/app, with the `card`
/// object pdev writes. It last changed `changed_age` before `NOW`, and
/// `source` holds the `pane_id` or `session_id` that filed it.
fn write_request(folder: &Path, id: &str, state: &str, changed_age: SignedDuration, source: Value) {
    let now: Timestamp = NOW.parse().unwrap();
    let mut request = json!({
        "version": 1,
        "id": id,
        "state": state,
        "card": {
            "tool": "",
            "action": "merge",
            "target": "#20",
            "where": "demo/app",
            "subject": "Add the thing",
        },
        "updated": (now - changed_age).to_string(),
    });
    request
        .as_object_mut()
        .unwrap()
        .extend(source.as_object().unwrap().clone());
    fs::write(folder.join(format!("{id}.json")), request.to_string()).unwrap();
}

/// Hubs read a request gone from a quick check as stale when its file
/// said `ran`, and repeated "approval waits" after the user approved.
/// Each row must give the file's own state, with `expired` for a
/// pending request past four hours, and name the running session that
/// filed it, newest change first.
#[test]
fn run_requests_shows_state_and_filing_session() {
    let (test_tools, requests) = make_tools_with_live_agents();
    let from_007 = json!({"pane_id": "w1:demo-kb-007-impl"});
    write_request(
        &requests,
        "aa0001",
        "ran",
        SignedDuration::from_mins(40),
        from_007.clone(),
    );
    write_request(
        &requests,
        "aa0002",
        "pending",
        SignedDuration::from_hours(5),
        from_007,
    );
    write_request(
        &requests,
        "aa0004",
        "pending",
        SignedDuration::from_mins(5),
        json!({"session_id": "ses_008"}),
    );
    write_request(
        &requests,
        "aa0005",
        "approved",
        SignedDuration::from_mins(2),
        json!({"pane_id": "w9:gone"}),
    );

    let outcome = run_requests(&test_tools.tools(), false, NOW.parse().unwrap()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "REF      SESSION           STATE     AGE    SUMMARY",
            "Aaa0005  -                 approved  2m     merge #20, demo/app",
            "Aaa0004  demo-kb-008-impl  pending   5m     merge #20, demo/app",
            "Aaa0001  demo-kb-007-impl  ran       40m    merge #20, demo/app",
            "Aaa0002  demo-kb-007-impl  expired   5h00m  merge #20, demo/app",
        ]
    );
}

/// Two requests were declined that nobody remembered declining, and
/// nothing said where the answers came from. A row must give the
/// `answered_via` pdev saves, in the text and the JSON.
#[test]
fn run_requests_names_answer_source() {
    let (test_tools, requests) = make_tools_with_live_agents();
    write_request(
        &requests,
        "aa0001",
        "declined",
        SignedDuration::from_mins(3),
        json!({"pane_id": "w1:demo-kb-007-impl", "answered_via": "popup key"}),
    );

    let text = run_requests(&test_tools.tools(), false, NOW.parse().unwrap()).unwrap();
    let json_line = run_requests(&test_tools.tools(), true, NOW.parse().unwrap()).unwrap();

    assert_eq!(
        text.lines[1],
        "Aaa0001  demo-kb-007-impl  declined (popup key)  3m   merge #20, demo/app"
    );
    let reply: Value = serde_json::from_str(&json_line.lines[0]).unwrap();
    assert_eq!(reply["requests"][0]["answered_via"], "popup key");
}

/// A running session's finished request from over a day ago, a closed
/// session's finished request, and a run that died weeks ago would
/// bury the requests a hub must act on, so they do not show beside
/// a running session's recent one.
#[test]
fn run_requests_hides_old_or_orphaned_requests() {
    let (test_tools, requests) = make_tools_with_live_agents();
    write_request(
        &requests,
        "aa0001",
        "ran",
        SignedDuration::from_mins(40),
        json!({"pane_id": "w1:demo-kb-007-impl"}),
    );
    write_request(
        &requests,
        "aa0003",
        "ran",
        SignedDuration::from_hours(30),
        json!({"pane_id": "w1:demo-kb-007-impl"}),
    );
    write_request(
        &requests,
        "aa0006",
        "ran",
        SignedDuration::from_mins(1),
        json!({"pane_id": "w9:gone"}),
    );
    write_request(
        &requests,
        "aa0007",
        "running",
        SignedDuration::from_hours(600),
        json!({"pane_id": "w9:gone"}),
    );

    let outcome = run_requests(&test_tools.tools(), false, NOW.parse().unwrap()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "REF      SESSION           STATE  AGE  SUMMARY",
            "Aaa0001  demo-kb-007-impl  ran    40m  merge #20, demo/app",
        ]
    );
}

/// pdev saves every tool's requests in one folder, each with a `card`
/// object that holds what the approval popup shows. A summary that
/// dropped the tool label, the target or the place would leave the
/// user unable to tell two waiting requests apart. A card with only
/// a label or only a place must show what it has, with no stray
/// punctuation. A file with an empty card or none must still show, as
/// `-`, since it may wait too.
#[test]
fn run_requests_summarizes_each_card_shape() {
    let (test_tools, requests) = make_tools_with_live_agents();
    let write_card = |id: &str, minutes: i64, card: Option<Value>| {
        let now: Timestamp = NOW.parse().unwrap();
        let mut request = json!({
            "version": 1,
            "id": id,
            "state": "pending",
            "pane_id": "w1:demo-kb-007-impl",
            "updated": (now - SignedDuration::from_mins(minutes)).to_string(),
        });
        if let Some(card) = card {
            request["card"] = card;
        }
        fs::write(requests.join(format!("{id}.json")), request.to_string()).unwrap();
    };
    let labelled = json!({"tool": "Tracker", "action": "close issue", "target": "#12", "where": "PROJ project"});
    let without_target =
        json!({"tool": "", "action": "create PR", "target": "", "where": "demo/app"});
    let label_only =
        json!({"tool": "Tracker", "action": "", "target": "", "where": "PROJ project"});
    let place_only = json!({"where": "demo/app"});
    write_card("bb0001", 1, Some(labelled));
    write_card("bb0002", 2, Some(without_target));
    write_card("bb0003", 3, Some(label_only));
    write_card("bb0004", 4, Some(place_only));
    write_card("bb0005", 5, Some(json!({})));
    write_card("bb0006", 6, None);

    let outcome = run_requests(&test_tools.tools(), false, NOW.parse().unwrap()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "REF      SESSION           STATE    AGE  SUMMARY",
            "Abb0001  demo-kb-007-impl  pending  1m   Tracker: close issue #12, PROJ project",
            "Abb0002  demo-kb-007-impl  pending  2m   create PR, demo/app",
            "Abb0003  demo-kb-007-impl  pending  3m   Tracker, PROJ project",
            "Abb0004  demo-kb-007-impl  pending  4m   demo/app",
            "Abb0005  demo-kb-007-impl  pending  5m   -",
            "Abb0006  demo-kb-007-impl  pending  6m   -",
        ]
    );
}

/// Agents read what a request changes from the `summary` key of
/// `--json`. Under another key name they would find nothing to tell
/// the user.
#[test]
fn run_requests_json_gives_summary_key() {
    let (test_tools, requests) = make_tools_with_live_agents();
    write_request(
        &requests,
        "aa0004",
        "pending",
        SignedDuration::from_mins(5),
        json!({"session_id": "ses_008"}),
    );

    let outcome = run_requests(&test_tools.tools(), true, NOW.parse().unwrap()).unwrap();

    let listed: Value = serde_json::from_str(&outcome.lines[0]).unwrap();
    assert_eq!(listed["requests"][0]["summary"], "merge #20, demo/app");
    assert!(listed["requests"][0]["answered_via"].is_null());
}

/// Regent's approval list shows how long each pending request has
/// before it expires, from `time_left`. A request the user already
/// approved no longer waits on them, so it gives null. A reader of
/// the JSON would otherwise take it for one that still waits.
#[test]
fn run_requests_json_gives_pending_time_left() {
    let (test_tools, requests) = make_tools_with_live_agents();
    let from_008 = json!({"session_id": "ses_008"});
    write_request(
        &requests,
        "aa0004",
        "pending",
        SignedDuration::from_mins(5),
        from_008.clone(),
    );
    write_request(
        &requests,
        "aa0005",
        "approved",
        SignedDuration::from_mins(9),
        from_008,
    );

    let outcome = run_requests(&test_tools.tools(), true, NOW.parse().unwrap()).unwrap();

    let listed: Value = serde_json::from_str(&outcome.lines[0]).unwrap();
    assert_eq!(listed["requests"][0]["time_left"], "3h55m");
    assert_eq!(listed["requests"][1]["time_left"], Value::Null);
}
