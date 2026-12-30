//! Does the work of `hub week`, which counts the user's own messages
//! last week, Monday to Sunday in local time, so the user can see
//! whether a change lets them reply less often.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use jiff::civil::{Date, DateTime};
use jiff::{SignedDuration, ToSpan, Zoned};

use crate::history::typed_text::read_typed_since;
use crate::shared::Outcome;
use crate::shared::{HubError, Tools};
use crate::watch::send_phone_notification;

/// A day with fewer of the user's messages is left out of the medians.
const ACTIVE_DAY_MESSAGES: usize = 20;

const HALF_HOUR: SignedDuration = SignedDuration::from_mins(30);

const NOTICE_TITLE: &str = "Your messages last week";

/// The user's own numbers to compare each week with, such as the
/// medians from before a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Baselines {
    pub messages: u32,
    pub half_hour_percent: u32,
    pub gap_minutes: u32,
}

/// Returns last week's lines from `build_week_notice`, and with a
/// `notifier`, such as `moshi-hook`, sends them to the phone too. Last
/// week is the one before `now`'s week, so a run on a Tuesday after a
/// missed Monday still reports Monday to Sunday. When `baselines_file`
/// does not exist, the lines show no baselines.
///
/// # Errors
///
/// `HubError::File` when `baselines_file` cannot be read or parsed,
/// before anything is sent. `HubError::Program` when the sessions
/// cannot be read, and `HubError::NotDone` when the notice was not
/// sent.
pub fn run_week(
    tools: &Tools<'_>,
    now: &Zoned,
    baselines_file: &Path,
    notifier: Option<&Path>,
) -> Result<Outcome, HubError> {
    let baselines = read_week_baselines(baselines_file)?;
    let time_zone = now.time_zone();
    let week_start = find_last_week_start(now.date());
    let since = week_start.to_zoned(time_zone.clone()).map_err(|error| {
        HubError::NotDone(format!("cannot place {week_start} in local time: {error}"))
    })?;
    let times: Vec<DateTime> = read_typed_since(&tools.programs, since.timestamp())?
        .into_iter()
        .map(|message| message.at.to_zoned(time_zone.clone()).datetime())
        .collect();
    let lines = build_week_notice(now.date(), &times, baselines.as_ref());
    if let Some(notifier) = notifier {
        send_phone_notification(notifier, NOTICE_TITLE, &lines.join("\n"))
            .map_err(HubError::NotDone)?;
    }
    Ok(Outcome { lines })
}

/// Returns the notice lines for the week before `today`'s week, from
/// the local times of the user's messages. Times outside that week are
/// left out. Each number is the median over the week's active days.
///
/// ```text
/// Median of 3 active days:
/// 30 messages a day (base 100)
/// 40% of half-hours active (base 50%)
/// Longest gap 111 min (base 60)
/// ```
///
/// Without `baselines`, the lines end before ` (base`. With no active
/// day, the one line is `No active day last week.`
pub fn build_week_notice(
    today: Date,
    times: &[DateTime],
    baselines: Option<&Baselines>,
) -> Vec<String> {
    let week_start = find_last_week_start(today);
    let week_end = week_start.saturating_add(7.days());
    let mut days: BTreeMap<Date, Vec<DateTime>> = BTreeMap::new();
    for &time in times {
        if (week_start..week_end).contains(&time.date()) {
            days.entry(time.date()).or_default().push(time);
        }
    }
    let active_days: Vec<DayCadence> = days
        .into_values()
        .filter(|day| day.len() >= ACTIVE_DAY_MESSAGES)
        .map(|mut day| {
            day.sort();
            measure_day(&day)
        })
        .collect();
    if active_days.is_empty() {
        return vec!["No active day last week.".to_owned()];
    }
    let messages = find_median(active_days.iter().map(|day| day.messages as f64));
    let share = find_median(active_days.iter().map(|day| day.half_hour_share));
    let gap_minutes = find_median(
        active_days
            .iter()
            .map(|day| day.longest_gap.as_secs_f64() / 60.0),
    );
    let day_word = if active_days.len() == 1 {
        "day"
    } else {
        "days"
    };
    let (base_messages, base_share, base_gap) = match baselines {
        Some(base) => (
            format!(" (base {})", base.messages),
            format!(" (base {}%)", base.half_hour_percent),
            format!(" (base {})", base.gap_minutes),
        ),
        None => Default::default(),
    };
    vec![
        format!("Median of {} active {day_word}:", active_days.len()),
        format!("{:.0} messages a day{base_messages}", messages.round()),
        format!(
            "{:.0}% of half-hours active{base_share}",
            (share * 100.0).round()
        ),
        format!("Longest gap {:.0} min{base_gap}", gap_minutes.round()),
    ]
}

/// Reads the baselines file, or returns `None` when there is none.
/// Blank lines and lines starting with `#` are skipped.
///
/// ```text
/// messages = 100
/// half_hours = 50
/// gap_minutes = 60
/// ```
fn read_week_baselines(path: &Path) -> Result<Option<Baselines>, HubError> {
    let bad_file = |reason: String| HubError::File {
        path: path.to_owned(),
        source: io::Error::new(io::ErrorKind::InvalidData, reason),
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(HubError::File {
                path: path.to_owned(),
                source,
            });
        }
    };
    let (mut messages, mut half_hour_percent, mut gap_minutes) = (None, None, None);
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let number = index + 1;
        let Some((key, value)) = line.split_once('=') else {
            return Err(bad_file(format!("line {number} is not key = value")));
        };
        let Ok(value) = value.trim().parse::<u32>() else {
            return Err(bad_file(format!("line {number} needs a whole number")));
        };
        match key.trim() {
            "messages" => messages = Some(value),
            "half_hours" => half_hour_percent = Some(value),
            "gap_minutes" => gap_minutes = Some(value),
            other => return Err(bad_file(format!("line {number} has unknown key {other}"))),
        }
    }
    match (messages, half_hour_percent, gap_minutes) {
        (Some(messages), Some(half_hour_percent), Some(gap_minutes)) => Ok(Some(Baselines {
            messages,
            half_hour_percent,
            gap_minutes,
        })),
        _ => Err(bad_file(
            "needs messages, half_hours and gap_minutes".to_owned(),
        )),
    }
}

/// One active day's numbers, before the medians.
struct DayCadence {
    messages: usize,
    /// From 0 to 1.
    half_hour_share: f64,
    longest_gap: SignedDuration,
}

/// Measures one day from its message times, oldest first. Half-hours
/// count from the day's first message, so a day with messages at
/// `09:00` and `10:10` spans three half-hours, and two of them hold a message.
fn measure_day(times: &[DateTime]) -> DayCadence {
    let first = times[0];
    let mut half_hours: Vec<i64> = times
        .iter()
        .map(|time| time.duration_since(first).as_secs() / HALF_HOUR.as_secs())
        .collect();
    let spanned = half_hours[half_hours.len() - 1] + 1;
    half_hours.dedup();
    let longest_gap = times
        .windows(2)
        .map(|pair| pair[1].duration_since(pair[0]))
        .max()
        .unwrap_or(SignedDuration::ZERO);
    DayCadence {
        messages: times.len(),
        half_hour_share: half_hours.len() as f64 / spanned as f64,
        longest_gap,
    }
}

/// Returns the middle value, or the mean of the two middle values for
/// an even count. `values` holds at least one value.
fn find_median(values: impl Iterator<Item = f64>) -> f64 {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}

/// Returns the Monday that starts the week before `today`'s week.
fn find_last_week_start(today: Date) -> Date {
    let days_since_monday = i64::from(today.weekday().to_monday_zero_offset());
    today.saturating_sub((days_since_monday + 7).days())
}
