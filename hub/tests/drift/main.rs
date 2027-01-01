//! Drift tests, which fail when a doc no longer matches the code.
//! `make check` runs them with `cargo test --test drift`, and plain
//! `cargo test` skips them. A test here only reads; `make docs` rewrites
//! a stale generated page.

mod help_list;
mod help_pages;
mod repomap;

use std::fs;
use std::path::Path;

/// Panics with the stale page message when the file at `page`, a path
/// under `hub/`, differs from `built`, the text the code builds now. A
/// missing page counts as empty.
fn assert_page_matches_code(page: &str, built: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(page);
    let on_disk = fs::read_to_string(path).unwrap_or_default();
    if let Some(difference) = describe_difference(page, &on_disk, built) {
        panic!("{difference}");
    }
}

/// Returns `None` when the two texts are equal. Otherwise returns the
/// stale page message, which names the first line that differs and the
/// command that rewrites the page.
fn describe_difference(page: &str, on_disk: &str, built: &str) -> Option<String> {
    if on_disk == built {
        return None;
    }
    let disk_lines: Vec<&str> = on_disk.lines().collect();
    let built_lines: Vec<&str> = built.lines().collect();
    let longest = disk_lines.len().max(built_lines.len());
    // When every line matches, the texts differ only in line endings,
    // such as a missing final newline, and the message names the line
    // after the last.
    let index = (0..longest)
        .find(|&index| disk_lines.get(index) != built_lines.get(index))
        .unwrap_or(longest);
    let line_number = index + 1;
    let disk_line = disk_lines.get(index).copied().unwrap_or("(no line)");
    let built_line = built_lines.get(index).copied().unwrap_or("(no line)");
    Some(format!(
        "{page} differs from the code at line {line_number}\n  page: {disk_line}\n  code: {built_line}\nrun: make docs"
    ))
}

/// The stale page message is all an agent sees when `make check` fails
/// on a page. It must name the first line that differs, even when the
/// page only ends early or keeps lines the code dropped, and the
/// command that fixes it.
#[test]
fn describe_difference_names_line_and_command() {
    let built = "## hub park\n- `--run <DIR>`: The hub's run folder\n";
    let cases = [
        (
            "changed-line",
            "## hub park\n- `--run <DIR>`: The run folder\n",
            "docs/reference/full-help.md differs from the code at line 2\n  page: - `--run <DIR>`: The run folder\n  code: - `--run <DIR>`: The hub's run folder\nrun: make docs",
        ),
        (
            "page-ends-early",
            "## hub park\n",
            "docs/reference/full-help.md differs from the code at line 2\n  page: (no line)\n  code: - `--run <DIR>`: The hub's run folder\nrun: make docs",
        ),
        (
            "page-keeps-extra-line",
            "## hub park\n- `--run <DIR>`: The hub's run folder\n- `--old`: A flag the code dropped\n",
            "docs/reference/full-help.md differs from the code at line 3\n  page: - `--old`: A flag the code dropped\n  code: (no line)\nrun: make docs",
        ),
    ];

    for (case_name, on_disk, expected) in cases {
        let difference = describe_difference("docs/reference/full-help.md", on_disk, built);

        assert_eq!(difference.as_deref(), Some(expected), "{case_name}");
    }
}
