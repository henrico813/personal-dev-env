mod common;

use hub::commands::typed::run_typed;
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::{self, TimeZone};
use serde_json::json;

use common::{OpenCodeRow, TestTools, write_opencode_db, write_opencode_subagent};

/// A fixed zone five hours behind UTC, so local midnight
/// differs from UTC midnight.
fn make_fixed_zone() -> TimeZone {
    TimeZone::fixed(tz::offset(-5))
}

/// Local midnight on 2026-12-16, which `--since 2026-12-16` reads as.
fn make_since_midnight() -> DateTime {
    "2026-12-16T00:00:00".parse().unwrap()
}

/// A hub lists a question as waiting unless it finds the user's
/// answer, so every line must be the user's own words from any
/// top-level session from local midnight on. Hub messages, watch
/// prods, a subagent's prompts from its parent agent, each session's
/// starting prompt and text from before local midnight, though after
/// UTC midnight, would read as answers the user never gave. A message's
/// line breaks print as spaces, so a line that `rg` finds by card key
/// still holds its time and session.
#[test]
fn run_typed_keeps_user_text_since_midnight() {
    let test_tools = TestTools::new();
    let make_user_row = |session, time: &str, text| OpenCodeRow {
        session,
        kind: "user",
        updated_ms: time.parse::<Timestamp>().unwrap().as_millisecond(),
        data: json!({ "text": text }),
    };
    let database_path = test_tools.build_opencode_path();
    write_opencode_db(
        &database_path,
        &[
            make_user_row("ses_hub", "2026-12-16T02:00:00Z", "You are the hub"),
            make_user_row("ses_hub", "2026-12-16T03:00:00Z", "late last night"),
            make_user_row("ses_hub", "2026-12-16T05:00:00Z", "start with the docs"),
            make_user_row("ses_build", "2026-12-16T06:30:00Z", "Read the handoff"),
            make_user_row("ses_hub", "2026-12-16T14:00:00Z", "hub: the user is away"),
            make_user_row(
                "ses_build",
                "2026-12-16T14:05:00Z",
                "hub watch: you are idle",
            ),
            make_user_row("ses_build", "2026-12-16T14:10:00Z", "From the hub: merged"),
            make_user_row("ses_hub", "2026-12-16T14:15:00Z", "do the small one first"),
            make_user_row("ses_build", "2026-12-16T14:20:00Z", "keep the old\nname"),
            make_user_row("ses_sub", "2026-12-16T14:22:00Z", "Review the plan"),
            make_user_row("ses_sub", "2026-12-16T14:25:00Z", "Round 2. Read the fix"),
        ],
    );
    write_opencode_subagent(&database_path, "ses_sub", "ses_hub");

    let outcome = run_typed(
        &test_tools.tools(),
        make_since_midnight(),
        &make_fixed_zone(),
    )
    .unwrap();

    assert_eq!(
        outcome.lines,
        [
            "2026-12-16 00:00 ses_hub start with the docs",
            "2026-12-16 09:15 ses_hub do the small one first",
            "2026-12-16 09:20 ses_build keep the old name",
        ]
    );
}

/// A hub reads the output to decide whether to ask again. Printing
/// nothing would look like a failed run, so with no message it prints
/// one line that says so, with the local start time.
#[test]
fn run_typed_says_so_when_nothing_typed() {
    let test_tools = TestTools::new();

    let outcome = run_typed(
        &test_tools.tools(),
        make_since_midnight(),
        &make_fixed_zone(),
    )
    .unwrap();

    assert_eq!(
        outcome.lines,
        ["The user typed nothing since 2026-12-16 00:00."]
    );
}
