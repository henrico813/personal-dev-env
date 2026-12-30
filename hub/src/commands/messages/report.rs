//! Reads the flags of `hub report`.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::commands::restart_watch;
use crate::messages::reports::{self, ReportRequest};
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct ReportArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// Do not read the header, so a bad header is saved as plain text
    /// and no status is recorded
    ///
    /// Use it for a plain report whose first line is ---, such as a
    /// note with front matter.
    #[arg(long)]
    pub raw: bool,
    /// The report file, or - for standard input
    // `None` reads standard input too.
    pub file: Option<PathBuf>,
}

pub fn run(args: &ReportArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let run = invocation.find_run(&args.run)?;
    let request = ReportRequest {
        text: read_report_text(invocation, args.file.as_deref())?,
        raw: args.raw,
        // A folder that is gone, such as a removed worktree,
        // must not stop a report. It then records no worktree.
        folder: invocation.read_current_folder().unwrap_or_default(),
    };
    let reported = reports::run_report(&invocation.tools, &run, &request, &invocation.now);
    // The report file exists when only its event failed, and
    // the hub learns of a report from the watch.
    let is_written = matches!(reported, Ok(_) | Err(HubError::PartlyDone { .. }));
    let watch_line = if is_written {
        restart_watch(invocation, &run, invocation.tools.state_folder)
    } else {
        None
    };
    let mut outcome = reported?;
    outcome.lines.extend(watch_line);
    Ok(outcome)
}

/// Returns the report text from FILE, or from standard input when FILE
/// is `-` or left out. A missing FILE with no `/` is most likely an
/// agent name from the old `hub report NAME` form, and gets a usage
/// error that says so.
fn read_report_text(invocation: &Invocation<'_>, file: Option<&Path>) -> Result<String, HubError> {
    match file {
        Some(path) if path != Path::new("-") => fs::read_to_string(path).map_err(|source| {
            let is_bare_word = !path.to_string_lossy().contains('/');
            if source.kind() == io::ErrorKind::NotFound && is_bare_word {
                return HubError::Usage(format!(
                    "no file {}; hub report takes no name, so pass FILE or -",
                    path.display()
                ));
            }
            HubError::File {
                path: path.to_owned(),
                source,
            }
        }),
        _ => {
            let mut text = String::new();
            (invocation.open_input)()
                .read_to_string(&mut text)
                .map_err(|source| HubError::File {
                    path: PathBuf::from("standard input"),
                    source,
                })?;
            Ok(text)
        }
    }
}
