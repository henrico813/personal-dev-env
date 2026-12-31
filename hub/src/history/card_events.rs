//! Builds one card's timeline of Log lines and events.
//! `hub timeline` and the board's card details page call
//! `build_timeline`, and its tests are in
//! `tests/hub/commands/history/timeline.rs`.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;
use std::time::SystemTime;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, Zoned};
use serde_json::{Map, Value, json};

use crate::external::cards::{CardKey, CardNote, LogLine};
use crate::shared::HubError;
use crate::shared::run_folder::RunFolder;
use crate::shared::run_folder_search::{list_run_folders, read_events_time};

/// How many days before today the timeline goes back.
const DAYS_KEPT: i64 = 7;

/// One entry of a card's timeline.
#[derive(Debug)]
pub(crate) enum TimelineEntry {
    /// A line of the card's Log, which has a day and no time of day.
    Log(LogLine),
    /// One line of a run's `events.jsonl`. `at` is its time in the
    /// caller's time zone, and `fields` holds every field of the line.
    Event {
        at: Zoned,
        fields: Map<String, Value>,
    },
}

impl TimelineEntry {
    /// Returns the line `hub timeline` prints, such as
    /// `2026-12-14 09:30 delivered name=demo-7-impl via=prompt` for an
    /// event and `2026-12-14       active: by worker-1` for a Log line.
    /// A field with no plain text form is left out, and `--json` shows it.
    pub(crate) fn format_line(&self) -> String {
        match self {
            // The blanks stand where an event has its time of day.
            TimelineEntry::Log(line) => format!("{}       {}", line.day, line.text),
            TimelineEntry::Event { at, fields } => {
                let event = fields
                    .get("event")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let mut line = format!("{} {event}", at.strftime("%Y-%m-%d %H:%M"));
                for (name, value) in fields {
                    let is_printed_already = name == "at" || name == "event";
                    if is_printed_already {
                        continue;
                    }
                    if let Some(text) = format_field_value(value) {
                        // Writing to a `String` cannot fail.
                        let _ = write!(line, " {name}={text}");
                    }
                }
                line
            }
        }
    }

    /// Returns the object `hub timeline --json` prints. An event gives
    /// every field of its line, and a Log line gives
    /// `{"day":"2026-12-14","log":"active: by worker-1"}`.
    pub(crate) fn to_json(&self) -> Value {
        match self {
            TimelineEntry::Log(line) => json!({"day": line.day.to_string(), "log": line.text}),
            TimelineEntry::Event { fields, .. } => Value::Object(fields.clone()),
        }
    }
}

/// Returns the card's Log lines and the events about the card from
/// today and the 7 days before it, oldest first. A Log line has no
/// time of day, so a day's Log lines come before that day's events.
///
/// An event is about the card when its `card` field is `key`, or when
/// its `name` or one of its `names` is a session of the card. The
/// events come from every run folder in `runs_folder` whose
/// `events.jsonl` changed in those days, and days are counted in the
/// time zone of `now`.
///
/// # Errors
///
/// `HubError::File` when `runs_folder` or an `events.jsonl` cannot be
/// read.
pub(crate) fn build_timeline(
    key: &CardKey,
    note: &CardNote,
    runs_folder: &Path,
    now: &Zoned,
) -> Result<Vec<TimelineEntry>, HubError> {
    let time_zone = now.time_zone();
    let first_day = now.date().saturating_sub(DAYS_KEPT.days());
    let mut entries: Vec<TimelineEntry> = note
        .log
        .iter()
        .filter(|line| line.day >= first_day)
        .cloned()
        .map(TimelineEntry::Log)
        .collect();
    let logged_names: BTreeSet<&str> = note
        .logged_sessions
        .iter()
        .map(|logged| logged.name.as_str())
        .collect();
    for run in list_run_folders(runs_folder)? {
        let Some(changed) = read_events_time(&run)? else {
            continue;
        };
        // A run whose `events.jsonl` last changed before the first day
        // holds nothing from these days, so it is not read.
        if !has_changed_since(changed, first_day, time_zone) {
            continue;
        }
        for (at, fields) in read_run_events(&run, time_zone)? {
            let is_recent = at.date() >= first_day;
            if is_recent && is_about_card(&fields, key, &logged_names) {
                entries.push(TimelineEntry::Event { at, fields });
            }
        }
    }
    // The sort is stable, so a day's Log lines keep their Log order.
    entries.sort_by_key(|entry| match entry {
        TimelineEntry::Log(line) => (line.day, None),
        TimelineEntry::Event { at, .. } => (at.date(), Some(at.timestamp())),
    });
    Ok(entries)
}

/// Tells whether a file that changed at `changed` did so on or after
/// `first_day`.
fn has_changed_since(changed: SystemTime, first_day: Date, time_zone: &TimeZone) -> bool {
    match Timestamp::try_from(changed) {
        Ok(changed) => changed.to_zoned(time_zone.clone()).date() >= first_day,
        // A file time that jiff cannot hold tells nothing, so the run is read.
        Err(_) => true,
    }
}

/// One event of `events.jsonl`, as its time in the timeline's time
/// zone and all its fields, `at` and `event` included.
type TimedEvent = (Zoned, Map<String, Value>);

/// Returns the time and fields of every event of one run's
/// `events.jsonl`, in file order. A line that is cut off, or lacks
/// `at` or `event`, is skipped.
fn read_run_events(run: &RunFolder, time_zone: &TimeZone) -> Result<Vec<TimedEvent>, HubError> {
    let text = run.read_optional_file("events.jsonl")?;
    Ok(text
        .lines()
        .filter_map(|line| parse_event(line, time_zone))
        .collect())
}

/// Reads one line of `events.jsonl`, such as
/// `{"at":"2026-12-14T09:30:00Z","event":"read","name":"demo-7-impl"}`.
/// The watch writes kinds of event the hub's own event type does not
/// hold, so the line is read as a plain JSON object.
fn parse_event(line: &str, time_zone: &TimeZone) -> Option<TimedEvent> {
    let fields: Map<String, Value> = serde_json::from_str(line).ok()?;
    let at: Timestamp = fields.get("at")?.as_str()?.parse().ok()?;
    fields.get("event")?.as_str()?;
    Some((at.to_zoned(time_zone.clone()), fields))
}

/// Tells whether an event names the card in its `card` field, or a
/// session of the card in `name` or `names`.
fn is_about_card(
    fields: &Map<String, Value>,
    key: &CardKey,
    logged_names: &BTreeSet<&str>,
) -> bool {
    let names_card = fields.get("card").and_then(Value::as_str) == Some(key.as_str());
    let one_name = fields.get("name").and_then(Value::as_str);
    let listed_names = fields
        .get("names")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    let names_session = one_name
        .into_iter()
        .chain(listed_names)
        .any(|name| is_session_of_card(name, key, logged_names));
    names_card || names_session
}

/// Tells whether a session name is one the card's Log links, or starts
/// with the card's key, as `demo-7-impl` does for `DEMO-7` and
/// `demo-70-impl` does not.
fn is_session_of_card(name: &str, key: &CardKey, logged_names: &BTreeSet<&str>) -> bool {
    let is_logged = logged_names.contains(name);
    let starts_with_key = CardKey::find_in_name(name).as_ref() == Some(key);
    is_logged || starts_with_key
}

/// Returns a field's value as a line shows it, with a list of texts
/// joined by commas, such as `a,b`. Gives `None` for an object, an
/// empty list, a list that holds anything but texts, and null.
fn format_field_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        // An empty list would print a bare `files=`.
        Value::Array(items) if items.is_empty() => None,
        Value::Array(items) => {
            let texts: Option<Vec<&str>> = items.iter().map(Value::as_str).collect();
            texts.map(|texts| texts.join(","))
        }
        Value::Null | Value::Object(_) => None,
    }
}
