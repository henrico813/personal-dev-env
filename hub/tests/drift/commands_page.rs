//! Checks that the command guide has a section for each command.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use clap::CommandFactory;
use hub::commands::cli::Cli;

/// A script author looks up what a command prints and its exit codes
/// under its `### NAME` heading in `docs/reference/commands.md`. A
/// command with no heading leaves them nothing to find, and a heading
/// for a command that is gone shows codes that no longer hold.
#[test]
fn commands_page_lists_every_visible_command() {
    let commands: BTreeSet<String> = Cli::command()
        .get_subcommands()
        .filter(|command| !command.is_hide_set())
        .map(|command| command.get_name().to_owned())
        .collect();
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/reference/commands.md");

    let headings: BTreeSet<String> = fs::read_to_string(page)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("### "))
        .map(ToOwned::to_owned)
        .collect();

    assert_eq!(headings, commands);
}
