//! Tests of the work in `src/history/week_counts.rs`.

use hub::history::week_counts::{Baselines, build_week_notice};
use jiff::ToSpan;
use jiff::civil::{Date, DateTime};

/// `count` message times, `every` minutes apart, from the local time
/// `start`, such as `2026-12-07T09:00`.
fn make_burst(start: &str, count: i64, every: i64) -> Vec<DateTime> {
    let start: DateTime = start.parse().unwrap();
    (0..count)
        .map(|index| start.saturating_add((index * every).minutes()))
        .collect()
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
