//! Builds flags.md from clap's command tree. Read `build_flags_page`
//! first.

use clap::{Arg, ArgAction, Command, Id};

use super::GENERATED_LINE;

/// The flags page's path under `hub/`. The writer and the drift test
/// both use it, so they cannot name different files.
pub const FLAGS_PAGE: &str = "docs/reference/flags.md";

/// The page's title, which follows the generated line.
const PAGE_TITLE: &str = "# hub flags\n";

/// Returns the text of the flags page, which has one section per
/// visible command of `cli`. A command's section comes before those of
/// its subcommands, in the order the code declares them.
///
/// The page comes from clap's data and usage lines, never from the
/// wrapped `--help` text, so the terminal's width cannot change it.
pub fn build_flags_page(mut cli: Command) -> String {
    // `build` gives each subcommand its usage line and copies each
    // global flag into the subcommands below it.
    cli.build();
    let mut page = format!("{GENERATED_LINE}{PAGE_TITLE}");
    let path = cli.get_name().to_owned();
    write_sections(&mut cli, &path, &[], &mut page);
    page
}

/// Adds the section of `command` to `page`, then the sections of its
/// visible subcommands. `inherited` names the global flags declared
/// above `command`, which clap copied into it.
fn write_sections(command: &mut Command, path: &str, inherited: &[Id], page: &mut String) {
    let usage = command.render_usage().to_string();
    let usage = usage.strip_prefix("Usage: ").unwrap_or(&usage);
    page.push_str(&format!("\n## {path}\n"));
    if let Some(about) = command.get_about() {
        page.push_str(&format!("\n{about}\n"));
    }
    page.push_str(&format!("\n`{usage}`\n"));
    let bullets = list_bullets(command, inherited);
    if !bullets.is_empty() {
        page.push_str(&format!("\n{}\n", bullets.join("\n")));
    }

    let mut inherited = inherited.to_vec();
    let globals = command.get_arguments().filter(|arg| arg.is_global_set());
    inherited.extend(globals.map(|arg| arg.get_id().clone()));
    // clap adds a `help` subcommand to each command that has subcommands.
    let subcommands = command
        .get_subcommands_mut()
        .filter(|subcommand| !subcommand.is_hide_set())
        .filter(|subcommand| subcommand.get_name() != "help");
    for subcommand in subcommands {
        let subcommand_path = format!("{path} {}", subcommand.get_name());
        write_sections(subcommand, &subcommand_path, inherited.as_slice(), page);
    }
}

/// Returns one bullet per visible argument of `command`, positionals
/// first, then flags, each in the order the code declares them. Leaves
/// out clap's own help flag and the flags in `inherited`.
fn list_bullets(command: &Command, inherited: &[Id]) -> Vec<String> {
    // `get_opts` would drop every flag that takes no value.
    let shown = command
        .get_arguments()
        .filter(|arg| !arg.is_hide_set())
        .filter(|arg| !is_help_flag(arg))
        .filter(|arg| {
            let is_inherited = inherited.contains(arg.get_id());
            !is_inherited
        });
    let (positionals, flags): (Vec<&Arg>, Vec<&Arg>) = shown.partition(|arg| arg.is_positional());
    positionals
        .into_iter()
        .chain(flags)
        .map(format_bullet)
        .collect()
}

/// Tells whether `arg` is the `-h, --help` flag, which clap adds to
/// every command.
fn is_help_flag(arg: &Arg) -> bool {
    matches!(
        arg.get_action(),
        ArgAction::Help | ArgAction::HelpShort | ArgAction::HelpLong
    )
}

/// Returns one argument's bullet, such as
/// ``- `--run <DIR>`: The hub's run folder``. Newlines in the short help
/// become spaces, and an argument with no help gets no `: ` part.
fn format_bullet(arg: &Arg) -> String {
    let name = match (arg.get_short(), arg.get_long()) {
        (Some(short), Some(_)) => format!("-{short}, {arg}"),
        _ => arg.to_string(),
    };
    let mut bullet = format!("- `{name}`");
    let help = arg.get_help().map(ToString::to_string).unwrap_or_default();
    let help = help.replace('\n', " ");
    if !help.is_empty() {
        bullet.push_str(&format!(": {help}"));
    }
    let notes = list_value_notes(arg);
    if !notes.is_empty() {
        bullet.push_str(&format!(" ({})", notes.join("; ")));
    }
    bullet
}

/// Returns the notes on the value of `arg`, such as `default impl` and
/// `values impl, plan`. A default or a value shows only when `--help`
/// shows it, so an on/off flag has neither, though clap gives it the
/// default `false`.
fn list_value_notes(arg: &Arg) -> Vec<String> {
    let mut notes = Vec::new();

    let takes_value = arg.get_action().takes_values();
    let hides_default = arg.is_hide_default_value_set();
    let shows_default = takes_value && !hides_default;
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    let has_default = !defaults.is_empty();
    if shows_default && has_default {
        notes.push(format!("default {}", defaults.join(", ")));
    }

    // An on/off flag has no possible values, so this needs no
    // `takes_value`.
    let values: Vec<String> = arg
        .get_possible_values()
        .iter()
        .filter(|value| !value.is_hide_set())
        .map(|value| value.get_name().to_owned())
        .collect();
    let shows_values = !arg.is_hide_possible_values_set();
    let has_values = !values.is_empty();
    if shows_values && has_values {
        notes.push(format!("values {}", values.join(", ")));
    }

    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The section headings and bullets of `page`, in page order,
    /// without the about and usage lines.
    fn list_headings_and_bullets(page: &str) -> Vec<&str> {
        page.lines()
            .filter(|line| line.starts_with("## ") || line.starts_with("- "))
            .collect()
    }

    /// A hidden command or flag, such as `board --control`, is one the
    /// user is not meant to type. `--help` leaves it out, and a page
    /// that showed it would teach readers to use it.
    #[test]
    fn hidden_commands_and_flags_are_left_out() {
        let dump = Arg::new("dump")
            .long("dump")
            .action(ArgAction::SetTrue)
            .help("Print the screen as JSON");
        let control = Arg::new("control")
            .long("control")
            .action(ArgAction::SetTrue)
            .hide(true)
            .help("Read steps from standard input");
        let token = Arg::new("token").long("token").help("The token to check");
        let cli = Command::new("hub")
            .subcommand(Command::new("board").arg(dump).arg(control))
            .subcommand(Command::new("secret").hide(true).arg(token));

        let page = build_flags_page(cli);

        assert_eq!(
            list_headings_and_bullets(&page),
            [
                "## hub",
                "## hub board",
                "- `--dump`: Print the screen as JSON"
            ]
        );
    }

    /// clap copies a global flag, such as `--run` of `hub rules`, into
    /// every subcommand below it. The page shows it once, under the
    /// command that declares it, or each subcommand would repeat it.
    #[test]
    fn global_flag_shows_under_its_command() {
        let run = Arg::new("run")
            .long("run")
            .value_name("DIR")
            .global(true)
            .help("The hub's run folder");
        let rules = Command::new("rules")
            .arg(run)
            .subcommand(Command::new("list"));
        let cli = Command::new("hub").subcommand(rules);

        let page = build_flags_page(cli);

        assert_eq!(
            list_headings_and_bullets(&page),
            [
                "## hub",
                "## hub rules",
                "- `--run <DIR>`: The hub's run folder",
                "## hub rules list",
            ]
        );
    }

    /// A reader finds a subcommand such as `hub watch run` right below
    /// `hub watch`, with its whole path as the heading. Sections sorted
    /// another way, or headed by the subcommand's name alone, would
    /// part it from its command. It also keeps clap's own `--help` flag
    /// and `help` subcommand, the same in every section, off the page.
    #[test]
    fn subcommands_follow_their_parent() {
        let watch = Command::new("watch").subcommand(Command::new("run"));
        let cli = Command::new("hub")
            .subcommand(watch)
            .subcommand(Command::new("send"));

        let page = build_flags_page(cli);

        assert_eq!(
            list_headings_and_bullets(&page),
            ["## hub", "## hub watch", "## hub watch run", "## hub send"]
        );
    }

    /// A bullet is the one place the page says what a flag takes. It
    /// must name the value, the default and the possible values that
    /// `--help` shows, or the reader opens each `--help` again.
    #[test]
    fn flag_bullet_shows_value_default_and_choices() {
        let mode = Arg::new("mode")
            .long("mode")
            .value_name("MODE")
            .value_parser(["impl", "plan"])
            .default_value("impl")
            .help("The kind of work");
        let cli = Command::new("hub").subcommand(Command::new("start").arg(mode));

        let page = build_flags_page(cli);

        assert_eq!(
            list_headings_and_bullets(&page),
            [
                "## hub",
                "## hub start",
                "- `--mode <MODE>`: The kind of work (default impl; values impl, plan)",
            ]
        );
    }

    /// clap gives every on/off flag the default `false` and hides it in
    /// `--help`, as it hides a default marked hidden. The page follows
    /// `--help`, or most bullets would end with `(default false)`. The
    /// on/off flag must still get its bullet.
    #[test]
    fn flag_bullet_hides_what_help_hides() {
        let dump = Arg::new("dump")
            .long("dump")
            .action(ArgAction::SetTrue)
            .help("Print the screen as JSON");
        let size = Arg::new("size")
            .long("size")
            .value_name("SIZE")
            .default_value("40x16")
            .hide_default_value(true)
            .help("The screen's size, 40x16 default");
        let cli = Command::new("hub").subcommand(Command::new("board").arg(dump).arg(size));

        let page = build_flags_page(cli);

        assert_eq!(
            list_headings_and_bullets(&page),
            [
                "## hub",
                "## hub board",
                "- `--dump`: Print the screen as JSON",
                "- `--size <SIZE>`: The screen's size, 40x16 default",
            ]
        );
    }

    /// A positional argument, such as the session name of `hub park`,
    /// has no `--` and is easy to drop from a list of flags. It gets a
    /// bullet above the flags, wherever the code declares it.
    #[test]
    fn positional_bullet_comes_before_flag_bullets() {
        let run = Arg::new("run")
            .long("run")
            .value_name("DIR")
            .help("The hub's run folder");
        let name = Arg::new("name")
            .value_name("NAME")
            .required(true)
            .help("The session's agent name");
        let cli = Command::new("hub").subcommand(Command::new("park").arg(run).arg(name));

        let page = build_flags_page(cli);

        assert_eq!(
            list_headings_and_bullets(&page),
            [
                "## hub",
                "## hub park",
                "- `<NAME>`: The session's agent name",
                "- `--run <DIR>`: The hub's run folder",
            ]
        );
    }
}
