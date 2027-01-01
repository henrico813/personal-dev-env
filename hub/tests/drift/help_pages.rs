//! Checks that the two help pages match the help in the code.

use clap::CommandFactory;
use hub::commands::cli::Cli;
use hub::reference::help::{FULL_HELP_PAGE, HelpLevel, SHORT_HELP_PAGE, build_help_page};

use crate::assert_page_matches_code;

/// The help pages are where a reader looks up every command without
/// running hub. Help changed in the code must fail here until
/// `make docs` rewrites both pages, or they describe a program that is
/// gone.
#[test]
fn help_pages_match_code() {
    let pages = [
        (SHORT_HELP_PAGE, HelpLevel::Short),
        (FULL_HELP_PAGE, HelpLevel::Full),
    ];

    for (page, level) in pages {
        assert_page_matches_code(page, &build_help_page(Cli::command(), level));
    }
}
