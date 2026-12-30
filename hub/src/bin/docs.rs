//! Writes the generated pages; run by make docs.

use std::path::Path;
use std::process::ExitCode;

use clap::CommandFactory;
use hub::commands::cli::Cli;
use hub::reference;

/// Writes each stale page under this crate's folder and prints one line
/// per page. Prints one `warning` line to standard error per bad
/// one-line summary and still exits 0. On an error, prints it and
/// returns its exit code.
fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    match reference::write_pages(root, Cli::command()) {
        Ok(written) => {
            for line in written.lines {
                println!("{line}");
            }
            for warning in written.warnings {
                eprintln!("warning: {warning}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("docs: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}
