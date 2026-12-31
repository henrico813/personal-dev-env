//! Checks that flags.md matches the flags in the code.

use clap::CommandFactory;
use hub::commands::cli::Cli;
use hub::reference::flags::{FLAGS_PAGE, build_flags_page};

use crate::assert_page_matches_code;

/// `docs/reference/flags.md` is where a reader compares the flags of
/// every command. A flag added, renamed or reworded in the code must
/// fail here until `make docs` rewrites the page, or the page describes
/// flags the program no longer has.
#[test]
fn flags_page_matches_code() {
    let built = build_flags_page(Cli::command());

    assert_page_matches_code(FLAGS_PAGE, &built);
}
