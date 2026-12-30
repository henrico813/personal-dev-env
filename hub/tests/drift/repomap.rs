//! Checks that repomap.md matches the summaries in the code.

use std::path::Path;

use hub::reference::repo_map::{REPO_MAP_PAGE, SUMMARY_LIMIT, build_repo_map};

use crate::assert_page_matches_code;

/// The repo map and its warnings, built from this crate's `src/` as
/// `make docs` builds them.
fn build_map_from_source() -> (String, Vec<String>) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    build_repo_map(&src).expect("every file under src/ can be read")
}

/// `docs/reference/repomap.md` is where an agent finds a source file
/// without opening each one. A file added, moved or given a new summary
/// must fail here until `make docs` rewrites the page, or the page
/// sends the agent to a file that is gone.
#[test]
fn repo_map_matches_code() {
    let (built, _warnings) = build_map_from_source();

    assert_page_matches_code(REPO_MAP_PAGE, &built);
}

/// The map is only as good as each file's first `//!` sentence. A file
/// with none shows a bare name, and a long one makes its line hard to
/// scan. The failure lists every such file at once, so one run shows all
/// the work.
#[test]
fn every_file_has_a_short_summary() {
    let (_page, warnings) = build_map_from_source();

    let bad_files = warnings.join("\n");
    assert!(
        warnings.is_empty(),
        "{bad_files}\n\
         no //! comment on line 1: add a //! sentence at the top of the file\n\
         summary over the limit: shorten the file's first //! sentence to {SUMMARY_LIMIT} characters or fewer\n\
         run: make docs"
    );
}
