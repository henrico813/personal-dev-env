//! Tests of `hub inbox`.

use std::time::Duration;

use hub::external::herdr::AgentStatus;
use hub::messages::delivery::run_inbox;
use hub::watch::news::{NextOptions, run_next};

use crate::commands::messages::send;
use crate::common::{TestTools, make_agent, make_time, read_events};

/// Runs one `hub next` check and returns its line.
fn check_once(test_tools: &TestTools) -> String {
    let options = NextOptions {
        timeout: Some(Duration::ZERO),
        poll: Duration::ZERO,
        json: false,
        process_id: 1,
        cwd: test_tools.path().to_owned(),
        start_reviews: false,
    };
    let outcome = run_next(&test_tools.tools(), &test_tools.run(), &options).unwrap();
    outcome.lines.join("\n")
}

/// A worker copies what `hub inbox` prints into its handoff. Each
/// printed message must count as delivered, or `hub next` sends it
/// again to a session that already has it.
#[test]
fn run_inbox_prints_held_and_marks_delivered() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];
    send(&test_tools.tools(), &test_tools, "docs-fix", "First.").unwrap();
    send(&test_tools.tools(), &test_tools, "docs-fix", "Second.").unwrap();
    let name = "docs-fix".parse().unwrap();
    let now = make_time("2026-11-11T22:20:00+00:00[UTC]");

    let outcome = run_inbox(&test_tools.run(), &name, &now).unwrap();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    check_once(&test_tools);

    assert_eq!(
        outcome.lines,
        [
            "2 held messages for docs-fix",
            "--- 22:14",
            "First.",
            "--- 22:14",
            "Second.",
        ]
    );
    assert_eq!(test_tools.herdr.prompts.borrow().len(), 0);
    let events = read_events(&test_tools.run_path());
    let via_inbox = events
        .iter()
        .filter(|event| event["via"] == "inbox")
        .count();
    assert_eq!(via_inbox, 2);
}
