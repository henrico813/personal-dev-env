//! Checks the command list of `hub --help` against each command.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use clap::CommandFactory;
use hub::commands::cli::Cli;

/// The headings of the `hub --help` list, in the order it shows them.
/// Each is a capability's name with a capital first letter.
const HEADINGS: [&str; 9] = [
    "Sessions",
    "Messages",
    "Watch",
    "Decisions",
    "Presence",
    "Auto",
    "Board",
    "Layout",
    "History",
];

/// Maps each command to the folder of its command file, so
/// `src/commands/layout/restore.rs` gives `restore` the capability
/// `layout`. Panics when two files give one command, since the
/// order the folders are read in would pick its capability.
fn read_command_capabilities() -> BTreeMap<String, String> {
    let commands = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
    let mut capabilities = BTreeMap::new();
    let mut command_files = BTreeMap::new();
    for folder in fs::read_dir(commands).unwrap() {
        let folder = folder.unwrap().path();
        if !folder.is_dir() {
            continue;
        }
        let capability = folder.file_name().unwrap().to_string_lossy().into_owned();
        for file in fs::read_dir(folder).unwrap() {
            let file = file.unwrap().path();
            let is_rust_file = file.extension().is_some_and(|extension| extension == "rs");
            if !is_rust_file {
                continue;
            }
            let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
            if stem == "mod" {
                continue;
            }
            let command = stem.replace('_', "-");
            if let Some(earlier) = command_files.insert(command.clone(), file.clone()) {
                panic!(
                    "{command} has two command files, {} and {}",
                    earlier.display(),
                    file.display()
                );
            }
            capabilities.insert(command, capability.clone());
        }
    }
    capabilities
}

/// The heading a command's line belongs under, such as `Layout` for
/// `restore`. Panics when the command has no command file, or
/// when its folder has no heading.
fn find_heading(capabilities: &BTreeMap<String, String>, command: &str) -> &'static str {
    let Some(capability) = capabilities.get(command) else {
        panic!("{command} has no file under src/commands/<capability>/");
    };
    let heading = HEADINGS
        .iter()
        .copied()
        .find(|heading| heading.to_lowercase() == *capability);
    let Some(heading) = heading else {
        panic!("src/commands/{capability}/ has no heading in HEADINGS");
    };
    heading
}

/// `hub --help` prints a command list written by hand, which once
/// kept `board` as "check the mouse in a pane" long after it became
/// the phone board. Each visible command's line must match the first
/// line of that command's help, and carry `*` exactly when the command
/// takes `--run`. Each line must also show once, under the heading of
/// its capability, the folder of its command file, or a reader who
/// looks under that heading does not find the command.
#[test]
fn help_list_matches_commands_and_their_capabilities() {
    let capabilities = read_command_capabilities();
    let mut expected: Vec<(String, String, String)> = Cli::command()
        .get_subcommands()
        .filter(|command| !command.is_hide_set())
        .map(|command| {
            let name = command.get_name();
            let takes_run = command.get_arguments().any(|arg| arg.get_id() == "run");
            let mark = if takes_run { "*" } else { "" };
            let about = command.get_about().map(ToString::to_string);
            (
                find_heading(&capabilities, name).to_owned(),
                format!("{name}{mark}"),
                about.unwrap_or_default(),
            )
        })
        .collect();
    // The sort is stable, so each group keeps the order of `Command`'s
    // variants.
    expected.sort_by_key(|(heading, _, _)| HEADINGS.iter().position(|known| known == heading));

    let help = Cli::command().render_help().to_string();
    let mut heading = "";
    let mut listed = Vec::new();
    for line in help.lines() {
        let command_line = line
            .strip_prefix("  ")
            .and_then(|rest| rest.split_once(' '));
        let is_blank = line.is_empty();
        let is_indented = line.starts_with(' ');
        if let Some((name, about)) = command_line {
            listed.push((
                heading.to_owned(),
                name.to_owned(),
                about.trim_start().to_owned(),
            ));
        } else if !is_blank && !is_indented {
            heading = line;
        }
    }

    assert_eq!(listed, expected);
}
