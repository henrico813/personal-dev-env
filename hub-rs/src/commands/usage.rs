//! Runs `hub usage`, which prints each model step of one local day, in
//! every program hub reads, as JSON for `session-review`'s day review.

use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::Outcome;
use crate::external::programs::ProgramName;
use crate::shared::{HubError, Tools};

/// Prints one line of JSON for each model step saved on `day` in
/// `time_zone`, oldest first, from every program, such as
/// `{"session":"ses_0a1b","title":"Fix login","at_ms":1797400000000,"provider":"claude-code","model":"claude-opus-5-5","tokens":{...}}`.
/// A day with no step prints nothing.
///
/// # Errors
///
/// `HubError::Usage` when the day is out of range in `time_zone`, and
/// `HubError::Program` when a program's sessions cannot be read.
pub fn run_usage(tools: &Tools<'_>, day: Date, time_zone: &TimeZone) -> Result<Outcome, HubError> {
    let out_of_range = |error: jiff::Error| HubError::Usage(format!("--date {day}: {error}"));
    let start = day.to_zoned(time_zone.clone()).map_err(out_of_range)?;
    let end = day
        .tomorrow()
        .and_then(|next| next.to_zoned(time_zone.clone()))
        .map_err(out_of_range)?;
    let mut steps = Vec::new();
    for name in ProgramName::ALL {
        let program = tools.programs.get(name);
        steps.extend(program.list_steps_between(start.timestamp(), end.timestamp())?);
    }
    steps.sort_by_key(|step| step.at_ms);
    let lines = steps
        .iter()
        .map(|step| serde_json::to_string(step).expect("a step serializes, since it holds no map"))
        .collect();
    Ok(Outcome { lines })
}
