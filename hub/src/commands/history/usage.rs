//! Reads the flags of `hub usage`.

use jiff::civil::Date;

use crate::commands::invocation::Invocation;
use crate::history::model_steps;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct UsageArgs {
    /// A local date, such as 2026-12-16
    #[arg(long, value_name = "DATE", value_parser = parse_date)]
    pub date: Date,
}

pub fn run(args: &UsageArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    model_steps::run_usage(&invocation.tools, args.date, invocation.now.time_zone())
}

/// Reads `--date` as a local date, such as `2026-12-16`.
fn parse_date(text: &str) -> Result<Date, String> {
    Date::strptime("%Y-%m-%d", text)
        .map_err(|_| format!("'{text}' is not a date such as 2026-12-16"))
}
