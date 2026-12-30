//! Reads the flags of `hub typed`.

use jiff::civil::{Date, DateTime, Time};

use crate::commands::invocation::Invocation;
use crate::history::typed_since;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct TypedArgs {
    /// A local date, which means its midnight, or a local date and
    /// time, such as 2026-12-16T09:00
    ///
    /// 2026-12-16 09:00 works too, the form each printed line starts
    /// with.
    #[arg(long, value_name = "TIME", value_parser = parse_since)]
    pub since: DateTime,
}

pub fn run(args: &TypedArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    typed_since::run_typed(&invocation.tools, args.since, invocation.now.time_zone())
}

/// Reads `--since` as a local date, which means its midnight, or a
/// local date and time, such as `2026-12-16T09:00` or
/// `2026-12-16 09:00`, the form `hub typed` prints.
fn parse_since(text: &str) -> Result<DateTime, String> {
    let with_time = ["%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"]
        .into_iter()
        .find_map(|format| DateTime::strptime(format, text).ok());
    with_time
        .or_else(|| {
            Date::strptime("%Y-%m-%d", text)
                .ok()
                .map(|date| date.to_datetime(Time::midnight()))
        })
        .ok_or_else(|| format!("'{text}' is not a date such as 2026-12-16 or 2026-12-16T09:00"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hub passes the day a question was asked, or a time `hub
    /// typed` printed, to `--since`. Refusing either form, or reading a
    /// date and time as the date alone, shows the wrong messages.
    #[test]
    fn parse_since_reads_date_or_date_time() {
        let cases = [
            ("date", "2026-12-16", "2026-12-16T00:00:00"),
            ("date-and-time", "2026-12-16T09:30", "2026-12-16T09:30:00"),
            ("printed-time", "2026-12-16 09:30", "2026-12-16T09:30:00"),
        ];

        for (case_name, text, expected) in cases {
            let parsed = parse_since(text).map(|time| time.to_string());

            assert_eq!(parsed.as_deref(), Ok(expected), "{case_name}");
        }
    }
}
