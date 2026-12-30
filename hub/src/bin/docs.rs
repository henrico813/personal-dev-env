//! Writes the generated pages; run by make docs.

use std::path::Path;
use std::process::ExitCode;

use clap::CommandFactory;
use hub::commands::cli::Cli;
use hub::reference;

/// Writes each stale page under this crate's folder and prints one line
/// per page. On an error, prints it and returns its exit code.
fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    match reference::write_pages(root, Cli::command()) {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("docs: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}
