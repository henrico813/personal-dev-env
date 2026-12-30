//! Checks the command list of `hub --help` against each command.

use clap::CommandFactory;
use hub::commands::cli::Cli;

/// `hub --help` prints a command list written by hand, which once
/// kept `board` as "check the mouse in a pane" long after it became
/// the phone board. Each visible command's line must match the first
/// line of that command's help, and carry `*` exactly when the command
/// takes `--run`.
#[test]
fn hub_help_list_matches_each_command() {
    let expected: Vec<(String, String)> = Cli::command()
        .get_subcommands()
        .filter(|command| !command.is_hide_set())
        .map(|command| {
            let takes_run = command.get_arguments().any(|arg| arg.get_id() == "run");
            let mark = if takes_run { "*" } else { "" };
            let about = command.get_about().map(ToString::to_string);
            (
                format!("{}{mark}", command.get_name()),
                about.unwrap_or_default(),
            )
        })
        .collect();

    let help = Cli::command().render_help().to_string();
    let listed: Vec<(String, String)> = help
        .lines()
        .filter_map(|line| line.strip_prefix("  ")?.split_once(' '))
        .map(|(name, about)| (name.to_owned(), about.trim_start().to_owned()))
        .collect();

    assert_eq!(listed, expected);
}
