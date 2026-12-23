mod common;

use std::fs;
use std::process::Command;

use hub::commands::week::{Baselines, build_week_notice, run_week};
use jiff::civil::{Date, DateTime};
use jiff::tz::{self, TimeZone};
use jiff::{Timestamp, ToSpan, Zoned};
use serde_json::json;

use common::{
    OpenCodeRow, TempFolder, TestTools, read_script_calls, write_opencode_db,
    write_opencode_session,
};

/// `count` message times, `every` minutes apart, from the local time
/// `start`, such as `2026-12-07T09:00`.
fn make_burst(start: &str, count: i64, every: i64) -> Vec<DateTime> {
    let start: DateTime = start.parse().unwrap();
    (0..count)
        .map(|index| start.saturating_add((index * every).minutes()))
        .collect()
}

/// Monday `2026-12-14T09:00`, five hours behind UTC, when the
/// `run_week` tests run.
fn make_monday_morning() -> Zoned {
    "2026-12-14T09:00"
        .parse::<DateTime>()
        .unwrap()
        .to_zoned(TimeZone::fixed(tz::offset(-5)))
        .unwrap()
}

/// One session whose 20 counted messages fall on Sunday evening five
/// hours behind UTC, but on Monday in UTC.
fn write_sunday_evening_session(test_tools: &TestTools) {
    let database_path = test_tools.build_opencode_path();
    let make_user_row = |at: &str| OpenCodeRow {
        session: "ses_test",
        kind: "user",
        updated_ms: at.parse::<Timestamp>().unwrap().as_millisecond(),
        data: json!({ "text": "go on" }),
    };
    // A session's first message is its starting prompt, which is not counted.
    let mut rows = vec![make_user_row("2026-12-14T02:00:00Z")];
    rows.extend((0..20).map(|minute| make_user_row(&format!("2026-12-14T03:{minute:02}:00Z"))));
    write_opencode_db(&database_path, &rows);
    write_opencode_session(&database_path, "ses_test", test_tools.path());
}

/// Each number must be the median over last week's days with 20 or
/// more messages, or the user compares the wrong days with the baseline.
/// A 19-message day, busy days just outside the week and a Tuesday run
/// day check the bounds, and four active days check the even-count median.
#[test]
fn build_week_notice_reports_last_week_medians() {
    let times = [
        make_burst("2026-12-06T09:00", 60, 1),
        make_burst("2026-12-07T09:00", 10, 1),
        make_burst("2026-12-07T11:00", 10, 1),
        make_burst("2026-12-09T09:00", 40, 5),
        make_burst("2026-12-10T09:00", 50, 1),
        make_burst("2026-12-11T09:00", 19, 1),
        make_burst("2026-12-13T08:00", 20, 1),
        make_burst("2026-12-13T12:00", 10, 1),
        make_burst("2026-12-14T09:00", 60, 1),
    ]
    .concat();
    let tuesday = Date::constant(2026, 12, 15);
    let baselines = Baselines {
        messages: 100,
        half_hour_percent: 50,
        gap_minutes: 60,
    };

    let lines = build_week_notice(tuesday, &times, Some(&baselines));

    assert_eq!(
        lines,
        [
            "Median of 4 active days:",
            "35 messages a day (base 100)",
            "70% of half-hours active (base 50%)",
            "Longest gap 58 min (base 60)",
        ]
    );
}

/// A week with only short days must give the line the user asked for,
/// not medians of nothing.
#[test]
fn build_week_notice_says_no_active_day() {
    let times = make_burst("2026-12-09T09:00", 19, 1);
    let monday = Date::constant(2026, 12, 14);

    let lines = build_week_notice(monday, &times, None);

    assert_eq!(lines, ["No active day last week."]);
}

/// The timer runs `hub week --send`, and the phone notice is all the
/// user sees. Its text must be the printed lines with the baselines
/// file's numbers, and days must be local, since UTC days would put
/// these Sunday messages on Monday and report no active day.
#[test]
fn run_week_sends_local_week_with_baselines() {
    let test_tools = TestTools::new();
    write_sunday_evening_session(&test_tools);
    let baselines_file = test_tools.path().join("week-baselines");
    fs::write(
        &baselines_file,
        "# Before the change\nmessages = 100\n\nhalf_hours = 50\ngap_minutes = 60\n",
    )
    .unwrap();
    let notifier = test_tools.write_script("moshi-hook", "", "", 0);

    let outcome = run_week(
        &test_tools.tools(),
        &make_monday_morning(),
        &baselines_file,
        Some(notifier.as_path()),
    )
    .unwrap();

    let expected = [
        "Median of 1 active day:",
        "20 messages a day (base 100)",
        "100% of half-hours active (base 50%)",
        "Longest gap 1 min (base 60)",
    ];
    assert_eq!(outcome.lines, expected);
    let message = expected.join("\n");
    assert_eq!(
        read_script_calls(&notifier),
        [[
            "notify",
            "--strict",
            "--source",
            "hub",
            "--title",
            "Your messages last week",
            message.as_str(),
        ]]
    );
}

/// The installer does not write the baselines file, so without one the
/// notice must still come, each line without its baseline.
#[test]
fn run_week_omits_base_without_baselines_file() {
    let test_tools = TestTools::new();
    write_sunday_evening_session(&test_tools);
    let missing_file = test_tools.path().join("week-baselines");

    let outcome = run_week(
        &test_tools.tools(),
        &make_monday_morning(),
        &missing_file,
        None,
    )
    .unwrap();

    assert_eq!(
        outcome.lines,
        [
            "Median of 1 active day:",
            "20 messages a day",
            "100% of half-hours active",
            "Longest gap 1 min",
        ]
    );
}

/// The service tries again only after `hub week --send` fails, so a
/// send that moshi-hook refused must fail the run, or that week's notice
/// is lost.
#[test]
fn run_week_fails_when_send_fails() {
    let test_tools = TestTools::new();
    write_sunday_evening_session(&test_tools);
    let missing_file = test_tools.path().join("week-baselines");
    let refusing = test_tools.write_script("moshi-hook", "", "rate limit reached", 1);

    let error = run_week(
        &test_tools.tools(),
        &make_monday_morning(),
        &missing_file,
        Some(refusing.as_path()),
    )
    .unwrap_err();

    assert_eq!(error.exit_code(), 3);
    assert_eq!(read_script_calls(&refusing).len(), 1);
}

/// A mistake in the baselines file must stop the run with the file,
/// and the line when there is one, so the user can fix it, and send
/// nothing. A missing key must fail too, or every baseline is lost.
#[test]
fn run_week_rejects_bad_baselines_file() {
    let cases = [
        (
            "not-a-number",
            "messages = 100\nhalf_hours = 50%\ngap_minutes = 60\n",
            "line 2 needs a whole number",
        ),
        (
            "missing-key",
            "messages = 100\nhalf_hours = 50\n",
            "needs messages, half_hours and gap_minutes",
        ),
    ];

    for (name, text, says) in cases {
        let test_tools = TestTools::new();
        let baselines_file = test_tools.path().join("week-baselines");
        fs::write(&baselines_file, text).unwrap();
        let notifier = test_tools.write_script("moshi-hook", "", "", 0);

        let error = run_week(
            &test_tools.tools(),
            &make_monday_morning(),
            &baselines_file,
            Some(notifier.as_path()),
        )
        .unwrap_err();

        assert_eq!(error.exit_code(), 1, "{name}");
        assert_eq!(
            error.to_string(),
            format!("{}: {says}", baselines_file.display()),
            "{name}"
        );
        assert!(read_script_calls(&notifier).is_empty(), "{name}");
    }
}

/// The timer runs `hub week --send`, which must find the baselines in
/// `$XDG_CONFIG_HOME/hub/week-baselines` and send the notice with
/// `moshi-hook`. A wrong path is no error, so the user would only lose
/// every `(base ...)`, and a wrong program name loses every notice.
#[test]
fn hub_week_send_notifies_with_config_baselines() {
    let home = TempFolder::new();
    let database_path = home.path().join(".local/share/opencode/opencode.db");
    fs::create_dir_all(database_path.parent().unwrap()).unwrap();
    // Noon UTC on last week's Wednesday, so the run, also in UTC, counts it.
    let today = Timestamp::now().to_zoned(TimeZone::UTC).date();
    let last_wednesday = today.saturating_sub((today.weekday().to_monday_zero_offset() + 5).days());
    let noon_ms = last_wednesday
        .at(12, 0, 0, 0)
        .to_zoned(TimeZone::UTC)
        .unwrap()
        .timestamp()
        .as_millisecond();
    // The first of these 21 messages is the session's starting prompt,
    // which is not counted.
    let rows: Vec<_> = (0..21)
        .map(|minute| OpenCodeRow {
            session: "ses_test",
            kind: "user",
            updated_ms: noon_ms + minute * 60_000,
            data: json!({ "text": "go on" }),
        })
        .collect();
    write_opencode_db(&database_path, &rows);
    write_opencode_session(&database_path, "ses_test", home.path());
    let config_home = home.path().join("config");
    fs::create_dir_all(config_home.join("hub")).unwrap();
    fs::write(
        config_home.join("hub/week-baselines"),
        "messages = 100\nhalf_hours = 50\ngap_minutes = 60\n",
    )
    .unwrap();

    // hub runs moshi-hook by name, so this fake comes first on PATH.
    let notifier = home.write_script("moshi-hook", "", "", 0);

    // The child gets only these variables, so the user's own sessions,
    // baselines and real moshi-hook in ~/.local/bin are never used.
    let output = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["week", "--send"])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", home.path().display()))
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", &config_home)
        .env("TZ", "UTC")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let calls = read_script_calls(&notifier);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let notice = calls[0].last().unwrap();
    assert!(notice.contains("20 messages a day (base 100)"), "{notice}");
}
