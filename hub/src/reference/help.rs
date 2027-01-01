//! Builds the short and full help pages. Read `build_help_page` first.

use clap::Command;

use super::GENERATED_LINE;

/// The page of every command's `-h` text, under `hub/`. The writer and
/// the drift test both use it, so they cannot name different files.
pub const SHORT_HELP_PAGE: &str = "docs/reference/short-help.md";

/// The page of every command's `--help` text, under `hub/`.
pub const FULL_HELP_PAGE: &str = "docs/reference/full-help.md";

/// The width the pages are drawn at, the phone width help is written
/// for. A fixed width keeps the page the same on any terminal.
const PAGE_WIDTH: usize = 40;

/// Which of clap's two help texts a page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpLevel {
    /// What `-h` prints: each command's first help line.
    Short,
    /// What `--help` prints: the whole help comment.
    Full,
}

/// Returns the text of one help page, with one section per visible
/// command of `cli`. A command's section comes before those of its
/// subcommands, in the order the code declares them. Each section holds
/// the help that `level` names, drawn at 40 columns.
pub fn build_help_page(cli: Command, level: HelpLevel) -> String {
    let title = match level {
        HelpLevel::Short => "# hub short help\n\nWhat `hub COMMAND -h` prints for each command.\n",
        HelpLevel::Full => {
            "# hub full help\n\nWhat `hub COMMAND --help` prints for each command.\n"
        }
    };
    // clap reads the terminal's width when none is set. `build` copies
    // this width into every subcommand, also over one a subcommand
    // sets, as `hub board` does, so its section is drawn at 40 and
    // not its own 39. `build` also gives each subcommand its usage line.
    let mut cli = cli.term_width(PAGE_WIDTH);
    cli.build();
    let mut page = format!("{GENERATED_LINE}{title}");
    let path = cli.get_name().to_owned();
    write_sections(&mut cli, &path, level, &mut page);
    page
}

/// Adds the section of `command` to `page`, then the sections of its
/// visible subcommands.
fn write_sections(command: &mut Command, path: &str, level: HelpLevel, page: &mut String) {
    let help = match level {
        HelpLevel::Short => command.render_help(),
        HelpLevel::Full => command.render_long_help(),
    };
    // clap pads some lines with spaces, which a Markdown page keeps.
    let help = help.to_string();
    let lines: Vec<&str> = help.lines().map(str::trim_end).collect();
    page.push_str(&format!("\n## {path}\n\n```text\n"));
    page.push_str(lines.join("\n").trim_end());
    page.push_str("\n```\n");

    // clap adds a `help` subcommand to each command that has subcommands.
    let subcommands = command
        .get_subcommands_mut()
        .filter(|subcommand| !subcommand.is_hide_set())
        .filter(|subcommand| subcommand.get_name() != "help");
    for subcommand in subcommands {
        let subcommand_path = format!("{path} {}", subcommand.get_name());
        write_sections(subcommand, &subcommand_path, level, page);
    }
}

#[cfg(test)]
mod tests {
    use clap::Arg;

    use super::*;

    /// The section headings of `page`, in page order.
    fn list_headings(page: &str) -> Vec<&str> {
        page.lines()
            .filter(|line| line.starts_with("## "))
            .collect()
    }

    /// A reader finds a subcommand such as `hub watch run` right below
    /// `hub watch`, headed by its whole path. A hidden command, which
    /// the user is not meant to type, and clap's own `help` subcommand
    /// stay off the page.
    #[test]
    fn sections_follow_parent_and_skip_hidden() {
        let watch = Command::new("watch").subcommand(Command::new("run"));
        let cli = Command::new("hub")
            .subcommand(watch)
            .subcommand(Command::new("secret").hide(true))
            .subcommand(Command::new("send"));

        let page = build_help_page(cli, HelpLevel::Short);

        assert_eq!(
            list_headings(&page),
            ["## hub", "## hub watch", "## hub watch run", "## hub send"]
        );
    }

    /// The short page shows what `-h` prints, the first paragraph, and
    /// the full page what `--help` prints, every paragraph.
    #[test]
    fn short_page_has_first_paragraph_and_full_page_all() {
        let park = Command::new("park")
            .about("Close one tab")
            .long_about("Close one tab\n\nA later hub send reopens it.");
        let cli = Command::new("hub").subcommand(park);

        let short = build_help_page(cli.clone(), HelpLevel::Short);
        let full = build_help_page(cli, HelpLevel::Full);

        assert!(short.contains("Close one tab"), "{short}");
        assert!(!short.contains("reopens"), "{short}");
        assert!(full.contains("A later hub send reopens it."), "{full}");
    }

    /// The page must not depend on the terminal of the one who runs
    /// make docs, or the drift test fails on another machine. Every
    /// line wraps at 40 columns whatever the terminal is.
    #[test]
    fn page_wraps_at_forty_columns() {
        let text = "word ".repeat(30);
        let flag = Arg::new("mode").long("mode").help(text.clone());
        let cli = Command::new("hub")
            .term_width(200)
            .subcommand(Command::new("start").long_about(text).arg(flag));

        let page = build_help_page(cli, HelpLevel::Full);

        // The page's title sits above the first section and is no help.
        let (_, sections) = page.split_once("\n## ").unwrap();
        let widest = sections.lines().map(|line| line.chars().count()).max();
        assert_eq!(widest, Some(40), "{page}");
    }
}
