//! Builds repomap.md from each file's one-line summary.
//!
//! Read `build_repo_map` first. `read_summary` holds the rule for what
//! a one-line summary is.

use std::fs;
use std::path::{Path, PathBuf};

use super::GENERATED_LINE;
use crate::shared::HubError;

/// The repo map's path under `hub/`. The writer and the drift test both
/// use it, so they cannot name different files.
pub const REPO_MAP_PAGE: &str = "docs/reference/repomap.md";

/// The most characters a one-line summary may hold, so each summary
/// fits one short line.
pub const SUMMARY_LIMIT: usize = 60;

/// The page's title and the sentence that says what the tree is. They
/// follow the generated line.
const PAGE_INTRO: &str = "# hub repo map\n\nEach line is a source file under `hub/src/` with its one-line summary,\nthe first sentence of the file's `//!` comment.\n";

/// A file's one-line summary, or why it has none.
#[derive(Debug, PartialEq, Eq)]
pub enum Summary {
    /// The first sentence, which fits `SUMMARY_LIMIT`.
    Found(String),
    /// The file does not start with a `//!` line that has text.
    Missing,
    /// The first sentence, which is longer than `SUMMARY_LIMIT`.
    TooLong(String),
}

/// Returns the text of the repo map, a tree of the folders and `.rs`
/// files under `src`, and one warning per file whose summary is missing
/// or too long, such as `src/board/seen.rs: no //! comment on line 1`.
///
/// In each folder the folders come first, then the files, each by name,
/// so the page is the same on every PC. The page shows a long summary
/// as found, and nothing for a missing one.
///
/// # Errors
///
/// `HubError::File` when a folder or file under `src` cannot be read.
pub fn build_repo_map(src: &Path) -> Result<(String, Vec<String>), HubError> {
    let mut warnings = Vec::new();
    let rows = draw_folder(src, "src", &mut warnings)?;
    // Every summary starts in one column, two spaces after the longest
    // label.
    let label_width = rows
        .iter()
        .map(|row| row.label.chars().count())
        .max()
        .unwrap_or(0);
    let mut page = format!("{GENERATED_LINE}{PAGE_INTRO}\n```text\nsrc/\n");
    for row in rows {
        if row.summary.is_empty() {
            page.push_str(&format!("{}\n", row.label));
        } else {
            page.push_str(&format!("{:label_width$}  {}\n", row.label, row.summary));
        }
    }
    page.push_str("```\n");
    Ok((page, warnings))
}

/// Returns the one-line summary of a file whose text is `source`, the
/// first sentence of the `//!` comment that starts on its first line.
/// The sentence ends at the first period outside backticks that a space
/// follows, so `repomap.md` and a backticked `a. b` do not end it.
pub fn read_summary(source: &str) -> Summary {
    let comment = join_first_paragraph(source);
    if comment.is_empty() {
        return Summary::Missing;
    }
    let sentence = take_first_sentence(&comment).to_owned();
    // The limit counts characters, not bytes, since a reader sees
    // characters.
    if sentence.chars().count() > SUMMARY_LIMIT {
        return Summary::TooLong(sentence);
    }
    Summary::Found(sentence)
}

/// One line of the tree, before the summaries are lined up.
struct Row {
    /// The branch marks and the name, such as `│   └── park.rs`.
    label: String,
    /// Empty for a folder and for a file with no summary.
    summary: String,
}

/// A folder or a `.rs` file directly inside a folder.
struct Entry {
    name: String,
    path: PathBuf,
    is_file: bool,
}

/// Returns the rows of everything under `folder`, drawn as if `folder`
/// were the tree's root, and adds a warning for each bad summary.
/// `shown_path` is the folder's path as a warning names it, such as
/// `src/watch`.
fn draw_folder(
    folder: &Path,
    shown_path: &str,
    warnings: &mut Vec<String>,
) -> Result<Vec<Row>, HubError> {
    // Each group is one entry's own row, then the rows under it.
    let mut groups = Vec::new();
    for entry in list_entries(folder)? {
        let shown_entry = format!("{shown_path}/{}", entry.name);
        if entry.is_file {
            let source = fs::read_to_string(&entry.path).map_err(|source| HubError::File {
                path: entry.path.clone(),
                source,
            })?;
            let summary = read_summary(&source);
            warnings.extend(describe_bad_summary(&shown_entry, &summary));
            let shown_summary = match summary {
                Summary::Found(sentence) | Summary::TooLong(sentence) => sentence,
                Summary::Missing => String::new(),
            };
            groups.push(vec![Row {
                label: entry.name,
                summary: shown_summary,
            }]);
            continue;
        }
        let rows_inside = draw_folder(&entry.path, &shown_entry, warnings)?;
        // A folder with no Rust file is left out, so a folder that a
        // move left empty on one PC does not change the page.
        if rows_inside.is_empty() {
            continue;
        }
        let mut group = vec![Row {
            label: format!("{}/", entry.name),
            summary: String::new(),
        }];
        group.extend(rows_inside);
        groups.push(group);
    }

    let last_group = groups.len().saturating_sub(1);
    let mut rows = Vec::new();
    for (group_index, group) in groups.into_iter().enumerate() {
        let is_last = group_index == last_group;
        let (branch, indent) = if is_last {
            ("└── ", "    ")
        } else {
            ("├── ", "│   ")
        };
        for (row_index, row) in group.into_iter().enumerate() {
            // The group's first row is the entry itself. The others
            // sit under it.
            let marks = if row_index == 0 { branch } else { indent };
            rows.push(Row {
                label: format!("{marks}{}", row.label),
                summary: row.summary,
            });
        }
    }
    Ok(rows)
}

/// Lists the folders and `.rs` files directly in `folder`, folders
/// first, each by name.
fn list_entries(folder: &Path) -> Result<Vec<Entry>, HubError> {
    let mut entries = Vec::new();
    let items = fs::read_dir(folder).map_err(|source| HubError::File {
        path: folder.to_owned(),
        source,
    })?;
    for item in items {
        let item = item.map_err(|source| HubError::File {
            path: folder.to_owned(),
            source,
        })?;
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let is_file = !path.is_dir();
        let is_rust_file = path.extension().is_some_and(|extension| extension == "rs");
        if is_file && !is_rust_file {
            continue;
        }
        entries.push(Entry {
            name,
            path,
            is_file,
        });
    }
    entries.sort_by_key(|entry| (entry.is_file, entry.name.clone()));
    Ok(entries)
}

/// Joins the text of the `//!` lines at the top of `source` with
/// spaces. Stops at the first line that is not `//!` or has no text.
fn join_first_paragraph(source: &str) -> String {
    let texts = source
        .lines()
        .map_while(|line| line.strip_prefix("//!"))
        .map(str::trim)
        .take_while(|text| !text.is_empty());
    texts.collect::<Vec<_>>().join(" ")
}

/// Returns `comment` up to and including the period that ends its first
/// sentence, or all of it when no period does.
fn take_first_sentence(comment: &str) -> &str {
    let mut is_in_code = false;
    let mut letters = comment.char_indices().peekable();
    while let Some((index, letter)) = letters.next() {
        if letter == '`' {
            is_in_code = !is_in_code;
        }
        let is_period_in_prose = letter == '.' && !is_in_code;
        let is_before_space = letters
            .peek()
            .is_some_and(|&(_, next_letter)| next_letter == ' ');
        if is_period_in_prose && is_before_space {
            return &comment[..=index];
        }
    }
    comment
}

/// Returns the warning for a missing or too long `summary` of the file
/// at `shown_path`, and `None` for one that fits.
fn describe_bad_summary(shown_path: &str, summary: &Summary) -> Option<String> {
    match summary {
        Summary::Found(_) => None,
        Summary::Missing => Some(format!("{shown_path}: no //! comment on line 1")),
        Summary::TooLong(sentence) => {
            let length = sentence.chars().count();
            Some(format!(
                "{shown_path}: summary is {length} characters, limit {SUMMARY_LIMIT}"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh source folder under the temp folder that holds each
    /// named file with its text. `test_name` keeps two tests apart.
    fn write_source_folder(test_name: &str, files: &[(&str, &str)]) -> PathBuf {
        let src = std::env::temp_dir().join(format!("hub-{test_name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&src);
        for (name, text) in files {
            let path = src.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        src
    }

    /// The map shows only a file's first sentence. A summary cut at the
    /// wrong period, or not cut at all, tells a reader the wrong thing
    /// about the file or fails the length check for no reason.
    #[test]
    fn read_summary_returns_first_sentence() {
        let cases = [
            (
                "two-sentences",
                "//! Parks one session. It also frees the tab.\n",
                "Parks one session.",
            ),
            (
                "period-inside-a-name",
                "//! Builds repomap.md from summaries.\n",
                "Builds repomap.md from summaries.",
            ),
            (
                "sentence-on-two-lines",
                "//! Parks one session and\n//! frees the tab. Then it stops.\n",
                "Parks one session and frees the tab.",
            ),
        ];

        for (case_name, source, expected) in cases {
            let summary = read_summary(source);

            assert_eq!(summary, Summary::Found(expected.to_owned()), "{case_name}");
        }
    }

    /// Comments quote output such as `no reply. ask again` in
    /// backticks. A period inside them must not end the sentence, or
    /// the map shows half a sentence with an open backtick.
    #[test]
    fn read_summary_skips_periods_inside_backticks() {
        let source = "//! Prints `no reply. ask again` for an empty `rules.md`. Then it stops.\n";

        let summary = read_summary(source);

        let expected = "Prints `no reply. ask again` for an empty `rules.md`.";
        assert_eq!(summary, Summary::Found(expected.to_owned()));
    }

    /// `make check` fails on a summary over 60 characters. A summary of
    /// exactly 60 characters must pass, even one with a letter of two
    /// bytes, and one of 61 must not, or the check and the docs disagree.
    #[test]
    fn read_summary_allows_sixty_rejects_sixty_one() {
        let sixty = "Parks every finished session and then frees the tab it held.";
        let sixty_with_accent = "Parks each finished session and then frees the café it held.";
        let sixty_one = "Parks every finished session and then frees the tabs it held.";
        let cases = [
            (
                "sixty-characters",
                format!("//! {sixty}\n"),
                Summary::Found(sixty.to_owned()),
            ),
            (
                "sixty-characters-sixty-one-bytes",
                format!("//! {sixty_with_accent}\n"),
                Summary::Found(sixty_with_accent.to_owned()),
            ),
            (
                "sixty-one-characters",
                format!("//! {sixty_one}\n"),
                Summary::TooLong(sixty_one.to_owned()),
            ),
        ];

        for (case_name, source, expected) in cases {
            let summary = read_summary(&source);

            assert_eq!(summary, expected, "{case_name}");
        }
    }

    /// The drift test compares the builder with its own page, so only
    /// this test checks the drawing and the order. A wrong mark or indent
    /// shows a file under the wrong folder, and the file system's order,
    /// which differs between PCs, makes the page stale on all but one.
    /// `herdr/` is the last entry of `external/`, the one place with a
    /// row under a last folder.
    #[test]
    fn build_repo_map_draws_nested_folders() {
        let files = [
            (
                "main.rs",
                "//! Reads the environment and runs one command.\n",
            ),
            ("commands/mod.rs", "//! Calls each command's file.\n"),
            (
                "commands/sessions/park.rs",
                "//! Reads the flags of hub park.\n",
            ),
            ("external/herdr/mod.rs", "//! Calls Herdr.\n"),
            (
                "sessions/closing.rs",
                "//! Closes and parks finished sessions.\n",
            ),
        ];
        let src = write_source_folder("nested-folders", &files);

        let (page, _warnings) = build_repo_map(&src).unwrap();
        let _ = fs::remove_dir_all(&src);

        let tree = "\
```text
src/
├── commands/
│   ├── sessions/
│   │   └── park.rs  Reads the flags of hub park.
│   └── mod.rs       Calls each command's file.
├── external/
│   └── herdr/
│       └── mod.rs   Calls Herdr.
├── sessions/
│   └── closing.rs   Closes and parks finished sessions.
└── main.rs          Reads the environment and runs one command.
```
";
        assert!(page.ends_with(tree), "{page}");
    }

    /// An editor's backup file or a folder that a move left empty is on
    /// one PC only. A page that listed either would be stale on every
    /// other PC and fail `make check` there.
    #[test]
    fn build_repo_map_skips_non_rust_entries() {
        let files = [
            ("main.rs", "//! Runs one command.\n"),
            ("notes.md", "Not a Rust file.\n"),
            ("drafts/notes.md", "Not a Rust file.\n"),
        ];
        let src = write_source_folder("non-rust-entries", &files);
        fs::create_dir_all(src.join("emptied")).unwrap();

        let (page, _warnings) = build_repo_map(&src).unwrap();
        let _ = fs::remove_dir_all(&src);

        let tree = "\
```text
src/
└── main.rs  Runs one command.
```
";
        assert!(page.ends_with(tree), "{page}");
    }

    /// `make docs` and `make check` print these lines to name each file
    /// that needs a summary. A dropped line, or one with the wrong
    /// folder, leaves a bad summary on the page that nobody is told of.
    #[test]
    fn build_repo_map_warns_each_bad_summary() {
        let sixty_one = "Parks every finished session and then frees the tabs it held.";
        let long_source = format!("//! {sixty_one}\n");
        let files = [
            ("main.rs", "//! Runs one command.\n"),
            ("late.rs", "#![allow(dead_code)]\n//! Starts on line 2.\n"),
            ("watch/phone.rs", long_source.as_str()),
        ];
        let src = write_source_folder("bad-summaries", &files);

        let (_page, warnings) = build_repo_map(&src).unwrap();
        let _ = fs::remove_dir_all(&src);

        // The lines come in the tree's order, folders first.
        assert_eq!(
            warnings,
            [
                "src/watch/phone.rs: summary is 61 characters, limit 60",
                "src/late.rs: no //! comment on line 1",
            ]
        );
    }
}
