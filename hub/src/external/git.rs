//! Finds a card's worktrees, unsaved work and merge state. No fetch
//! runs, so a branch pushed from elsewhere looks unpushed and its
//! session stays.
//!
//! `list_changed_files` and `read_tree_hash_and_dirty_flag` say what a
//! worktree holds when a worker reports, so no report has to be
//! trusted for it.
//!
//! `read_merge_tree_state` says whether a worktree's branch still
//! merges with its base.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde::{Deserialize, Serialize};

use super::cards::CardKey;

/// What a session's worktrees hold that only they hold. From worst to
/// best, a git failure, then files, then commits, then clean.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsaved {
    /// Nothing; every file is committed and every commit pushed.
    Clean,
    /// Uncommitted files exist in this worktree.
    Files(PathBuf),
    /// No remote branch holds these commits, in this worktree.
    Commits(PathBuf),
    /// git's own message.
    GitFailed(String),
    /// The session cannot be parked or closed, so git did not look.
    NotChecked,
}

/// How a worktree's `HEAD` stands against its base, as
/// `read_merge_tree_state` reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeTreeState {
    /// `HEAD` holds every commit of the base.
    UpToDate,
    /// The base has commits `HEAD` lacks, and they merge cleanly.
    CleanBehind { commits: u32 },
    /// The text of these files conflicts, which a rebase can settle.
    TextConflict { files: Vec<PathBuf> },
    /// A conflict no rebase can settle, such as a deleted or binary
    /// file. `reason` is git's word for it, such as `binary`.
    StructuralConflict { files: Vec<PathBuf>, reason: String },
}

impl MergeTreeState {
    /// Returns the words the board shows, `behind` or
    /// `conflict (2 files)`, and `None` when up to date.
    pub fn format_words(&self) -> Option<String> {
        match self {
            MergeTreeState::UpToDate => None,
            MergeTreeState::CleanBehind { .. } => Some("behind".to_owned()),
            MergeTreeState::TextConflict { files }
            | MergeTreeState::StructuralConflict { files, .. } => {
                let noun = if files.len() == 1 { "file" } else { "files" };
                Some(format!("conflict ({} {noun})", files.len()))
            }
        }
    }
}

/// A git call that failed.
#[derive(Debug)]
pub enum GitError {
    NotInstalled,
    /// git exited nonzero, or gave no answer the hub can use.
    Failed {
        folder: PathBuf,
        message: String,
    },
}

/// One file that differs from the merge base. `change` is git's
/// letter for how, such as `A` for added, `M` for modified and `D`
/// for deleted.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChangedFile {
    pub path: PathBuf,
    pub change: char,
}

/// Writes the failure's message, with the folder when git ran.
impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::NotInstalled => formatter.write_str("git is not installed"),
            GitError::Failed { folder, message } => {
                write!(formatter, "{message} in {}", folder.display())
            }
        }
    }
}

/// Returns the linked worktrees that hold the agent's folders or, with
/// a key, whose branch names it. Never returns the main checkout,
/// which holds the user's own files, or a worktree whose folder is
/// gone. A folder that is gone or not in a repository is skipped.
pub fn find_card_worktrees(
    folders: &[PathBuf],
    key: Option<&CardKey>,
) -> Result<Vec<PathBuf>, GitError> {
    let lower_key = key.map(CardKey::to_lowercase);
    let mut found: Vec<PathBuf> = Vec::new();
    for folder in folders {
        // Herdr adds this mark to a removed folder, such as a merged
        // worktree.
        let text = folder.to_string_lossy();
        let folder = Path::new(text.strip_suffix(" (deleted)").unwrap_or(&text));
        if !folder.is_dir() || !is_in_repository(folder) {
            continue;
        }
        // git prints each worktree's real path, without symbolic links.
        let real_folder = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
        let listing = run_git(folder, &["worktree", "list", "--porcelain"])?;
        for (worktree, branch) in parse_worktree_list(&listing) {
            let in_use = real_folder.starts_with(&worktree);
            let names_key = lower_key.as_deref().is_some_and(|key| branch.contains(key));
            if (in_use || names_key) && worktree.is_dir() && !found.contains(&worktree) {
                found.push(worktree);
            }
        }
    }
    Ok(found)
}

/// The linked worktrees of each repository that one board read looks
/// into, listed once per repository however many cards work in it.
#[derive(Default)]
pub(crate) struct WorktreeLists {
    /// Keyed by the repository's common git folder, which all of its
    /// worktrees share.
    by_repository: BTreeMap<PathBuf, Vec<(PathBuf, String)>>,
}

impl WorktreeLists {
    /// Returns each linked worktree of the repository that holds
    /// `folder`, with its branch.
    fn list_for_folder(&mut self, folder: &Path) -> Result<&[(PathBuf, String)], GitError> {
        let common_folder = run_git(
            folder,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let worktrees = match self.by_repository.entry(PathBuf::from(common_folder)) {
            Entry::Occupied(listed) => listed.into_mut(),
            Entry::Vacant(unlisted) => {
                let listing = run_git(folder, &["worktree", "list", "--porcelain"])?;
                unlisted.insert(parse_worktree_list(&listing))
            }
        };
        Ok(worktrees.as_slice())
    }
}

/// Returns the card's linked worktree. That is the innermost one that
/// holds one of the agent's folders, else the first whose branch names
/// the key as a whole part, as `feat/demo-13-fix` names `DEMO-13`.
/// A held worktree counts whatever its branch, since a branch often
/// carries a plan's key and not the card's. Returns `None` when
/// neither exists. Like `find_card_worktrees`, it skips the main
/// checkout and each folder that is gone.
pub(crate) fn find_card_worktree(
    lists: &mut WorktreeLists,
    folders: &[PathBuf],
    key: &CardKey,
) -> Result<Option<PathBuf>, GitError> {
    let lower_key = key.to_lowercase();
    let mut named_by_branch = None;
    for folder in folders {
        if !is_usable_folder(folder) {
            continue;
        }
        // git prints each worktree's real path, without symbolic links.
        let real_folder = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
        let worktrees = lists.list_for_folder(folder)?;
        let mut present = worktrees.iter().filter(|(worktree, _)| worktree.is_dir());
        // A worktree can sit inside another one's folder.
        let holding = present
            .clone()
            .filter(|(worktree, _)| real_folder.starts_with(worktree))
            .max_by_key(|(worktree, _)| worktree.as_os_str().len());
        if let Some((worktree, _)) = holding {
            return Ok(Some(worktree.clone()));
        }
        if named_by_branch.is_none() {
            let named = present.find(|(_, branch)| is_branch_of_card(branch, &lower_key));
            named_by_branch = named.map(|(worktree, _)| worktree.clone());
        }
    }
    Ok(named_by_branch)
}

/// Returns the main checkout of the repository that holds `folder`.
/// For a folder in a linked worktree, that is the checkout the
/// worktree was added from.
/// Returns `None` for a folder that is gone or in no repository.
pub(crate) fn find_main_checkout(folder: &Path) -> Result<Option<PathBuf>, GitError> {
    let is_folder = folder.is_dir();
    let is_in_repo = is_in_repository(folder);
    if !is_folder || !is_in_repo {
        return Ok(None);
    }
    let listing = run_git(folder, &["worktree", "list", "--porcelain"])?;
    // git lists the main checkout first, from any worktree.
    let first_line = listing.lines().next().unwrap_or_default();
    Ok(first_line.strip_prefix("worktree ").map(PathBuf::from))
}

/// Returns files, commits or clean for one worktree.
pub fn check_unsaved(worktree: &Path) -> Result<Unsaved, GitError> {
    // A repository that sets `status.showUntrackedFiles` to `no` would
    // otherwise hide a worker's new files.
    let status_args = ["status", "--porcelain", "--untracked-files=normal"];
    if !run_git(worktree, &status_args)?.is_empty() {
        return Ok(Unsaved::Files(worktree.to_owned()));
    }
    let unpushed = run_git(worktree, &["rev-list", "HEAD", "--not", "--remotes"])?;
    if !unpushed.is_empty() {
        return Ok(Unsaved::Commits(worktree.to_owned()));
    }
    Ok(Unsaved::Clean)
}

/// Returns the ref the merge base is taken against, the first remote
/// `HEAD` by name, else local `main`, else `master`. Reads local refs
/// only.
pub(crate) fn find_default_branch(worktree: &Path) -> Result<String, GitError> {
    let refs = run_git(
        worktree,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/remotes/*/HEAD",
            "refs/heads/main",
            "refs/heads/master",
        ],
    )?;
    // git sorts the names, so `main` comes before `master`.
    let remote_head = refs.lines().find(|name| name.starts_with("refs/remotes/"));
    let default_branch = remote_head.or_else(|| refs.lines().next());
    match default_branch {
        Some(name) => Ok(name.to_owned()),
        None => Err(GitError::Failed {
            folder: worktree.to_owned(),
            message: "no default branch, since no remote HEAD, main or master exists".to_owned(),
        }),
    }
}

/// Tells whether the worktree's `HEAD` still merges with `base_ref`.
/// `git merge-tree` works the merge out in the object store, so no
/// ref, index or file changes. Reads local refs only, so a base that
/// moved on the remote counts once someone fetches it.
pub fn read_merge_tree_state(worktree: &Path, base_ref: &str) -> Result<MergeTreeState, GitError> {
    let missing_commits = format!("HEAD..{base_ref}");
    let count = run_git(worktree, &["rev-list", "--count", &missing_commits])?;
    let Ok(commits) = count.parse::<u32>() else {
        return Err(GitError::Failed {
            folder: worktree.to_owned(),
            message: format!("git rev-list --count printed {count}"),
        });
    };
    if commits == 0 {
        return Ok(MergeTreeState::UpToDate);
    }
    let merge_args = [
        "merge-tree",
        "--write-tree",
        "-z",
        "--name-only",
        "HEAD",
        base_ref,
    ];
    let output = run_git_for_output(worktree, &merge_args)?;
    // Exit code 1 with a tree ID means a conflict. Any other nonzero
    // code is a failure, and so is exit code 1 with no tree ID, which
    // git gives for a ref that does not exist.
    let conflict = match output.status.code() {
        Some(0) => return Ok(MergeTreeState::CleanBehind { commits }),
        Some(1) => parse_merge_conflict(&String::from_utf8_lossy(&output.stdout)),
        _ => None,
    };
    conflict.ok_or_else(|| make_exit_error(worktree, &output))
}

/// Returns the full ID of the commit that `rev` names, such as a
/// branch.
pub(crate) fn read_commit_id(worktree: &Path, rev: &str) -> Result<String, GitError> {
    run_git(worktree, &["rev-parse", "--verify", rev])
}

/// Returns each file changed since the merge base, with how it
/// changed, in path order. Uncommitted and untracked files count.
pub(crate) fn list_changed_files(
    worktree: &Path,
    base_ref: &str,
) -> Result<Vec<ChangedFile>, GitError> {
    let merge_base = run_git(worktree, &["merge-base", base_ref, "HEAD"])?;
    // Comparing the merge base with the worktree's files, not with
    // `HEAD`, covers committed, staged and unstaged changes in one list.
    let diff_args = [
        "diff",
        "--name-status",
        "--no-renames",
        "-z",
        merge_base.as_str(),
    ];
    let tracked = run_git(worktree, &diff_args)?;
    let untracked_args = ["ls-files", "--others", "--exclude-standard", "-z"];
    let untracked = run_git(worktree, &untracked_args)?;
    let mut files = parse_name_status(&tracked);
    files.extend(split_nul_list(&untracked).map(|path| ChangedFile {
        path: PathBuf::from(path),
        change: 'A',
    }));
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(files)
}

/// Returns the tree hash of `HEAD`, and whether uncommitted or
/// untracked files exist.
pub(crate) fn read_tree_hash_and_dirty_flag(worktree: &Path) -> Result<(String, bool), GitError> {
    let tree_hash = run_git(worktree, &["rev-parse", "HEAD^{tree}"])?;
    // The same call `check_unsaved` makes, so both agree on what is
    // uncommitted.
    let status_args = ["status", "--porcelain", "--untracked-files=normal"];
    let dirty = !run_git(worktree, &status_args)?.is_empty();
    Ok((tree_hash, dirty))
}

/// Tells whether a folder or one of its parents holds `.git`.
fn is_in_repository(folder: &Path) -> bool {
    folder.ancestors().any(|path| path.join(".git").exists())
}

/// Runs git in `folder` and returns what it printed.
fn run_git(folder: &Path, args: &[&str]) -> Result<String, GitError> {
    let output = run_git_for_output(folder, args)?;
    if !output.status.success() {
        return Err(make_exit_error(folder, &output));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Runs git in `folder` and returns its output with the exit code,
/// for a call such as `merge-tree` whose nonzero exit is an answer.
fn run_git_for_output(folder: &Path, args: &[&str]) -> Result<Output, GitError> {
    Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => GitError::NotInstalled,
            _ => GitError::Failed {
                folder: folder.to_owned(),
                message: format!("cannot run git: {error}"),
            },
        })
}

/// Returns the error for a git call that ended badly, with git's own
/// message when it printed one.
fn make_exit_error(folder: &Path, output: &Output) -> GitError {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    GitError::Failed {
        folder: folder.to_owned(),
        message: if stderr.is_empty() {
            format!("git ended with {}", output.status)
        } else {
            stderr
        },
    }
}

/// Tells whether the folder exists and it or a parent holds `.git`.
fn is_usable_folder(folder: &Path) -> bool {
    folder.is_dir() && is_in_repository(folder)
}

/// Tells whether the branch names the card's lower-case key as a whole
/// part. `feat/demo-13-fix` names `demo-13`, and `feat/demo-130-fix`
/// and `feat/xdemo-13-fix` do not.
fn is_branch_of_card(branch: &str, lower_key: &str) -> bool {
    branch.match_indices(lower_key).any(|(start, found)| {
        let before = &branch[..start];
        let rest = &branch[start + found.len()..];
        let starts_part = before.is_empty() || before.ends_with('/');
        let ends_part = rest.is_empty() || rest.starts_with(['-', '/']);
        starts_part && ends_part
    })
}

/// Returns each linked worktree and its branch from
/// `git worktree list --porcelain`, whose blocks are split by a blank
/// line. git lists the main checkout first, and it is left out. A
/// detached worktree has an empty branch.
fn parse_worktree_list(text: &str) -> Vec<(PathBuf, String)> {
    text.split("\n\n")
        .skip(1)
        .filter_map(|block| {
            let mut worktree = None;
            let mut branch = String::new();
            for line in block.lines() {
                if let Some(path) = line.strip_prefix("worktree ") {
                    worktree = Some(PathBuf::from(path));
                } else if let Some(name) = line.strip_prefix("branch ") {
                    branch = name.to_owned();
                }
            }
            worktree.map(|worktree| (worktree, branch))
        })
        .collect()
}

/// Returns the files of `git diff --name-status -z`, which prints each
/// letter and then its path, both ended by a NUL byte.
fn parse_name_status(text: &str) -> Vec<ChangedFile> {
    let parts: Vec<&str> = split_nul_list(text).collect();
    parts
        .as_chunks::<2>()
        .0
        .iter()
        .filter_map(|pair| {
            let change = pair[0].chars().next()?;
            Some(ChangedFile {
                path: PathBuf::from(pair[1]),
                change,
            })
        })
        .collect()
}

/// Reads the `-z --name-only` output of a `git merge-tree` that found
/// a conflict. The tree ID comes first, then each conflicted path, an
/// empty field, and one group per message, as a path count, that many
/// paths, a type such as `CONFLICT (binary)` and the message's text.
/// Returns `None` when git printed no tree ID.
fn parse_merge_conflict(text: &str) -> Option<MergeTreeState> {
    // `split_nul_list` would drop the empty field that ends the paths.
    let mut fields = text.split('\0');
    fields.next().filter(|tree_id| !tree_id.is_empty())?;
    let conflicted: Vec<PathBuf> = fields
        .by_ref()
        .take_while(|field| !field.is_empty())
        .map(PathBuf::from)
        .collect();
    let mut structural = None;
    while let Some(Ok(path_count)) = fields.next().map(str::parse::<usize>) {
        let paths: Vec<PathBuf> = fields
            .by_ref()
            .take(path_count)
            .map(PathBuf::from)
            .collect();
        // The group's type follows its paths, and then the message's
        // text.
        let Some(kind) = fields.next() else {
            break;
        };
        fields.next();
        // A rebase can settle a conflict in text, and no other kind.
        // git writes some types with no space, such as
        // `CONFLICT(directory rename collision)`.
        let is_conflict = kind.starts_with("CONFLICT");
        let is_text_conflict = kind == "CONFLICT (contents)";
        let is_first = structural.is_none();
        if is_conflict && !is_text_conflict && is_first {
            let reason = kind.trim_start_matches("CONFLICT").trim();
            let reason = reason.trim_matches(['(', ')']).to_owned();
            structural = Some((reason, paths));
        }
    }
    Some(match structural {
        Some((reason, paths)) => {
            // A directory rename collision names its paths only in its
            // own group, and git lists no conflicted path for it.
            let files = if conflicted.is_empty() {
                paths
            } else {
                conflicted
            };
            MergeTreeState::StructuralConflict { files, reason }
        }
        None => MergeTreeState::TextConflict { files: conflicted },
    })
}

/// Splits git's `-z` output, where a NUL byte ends each item.
fn split_nul_list(text: &str) -> impl Iterator<Item = &str> {
    text.split('\0').filter(|item| !item.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The main checkout holds the user's own files, which are never a
    /// card's unsaved work. Counting it would keep every session open
    /// forever, since the user always has something uncommitted there.
    #[test]
    fn parse_worktree_list_skips_main_checkout() {
        let listing = "worktree /home/u/repo\n\
                       HEAD 1111111111111111111111111111111111111111\n\
                       branch refs/heads/main\n\
                       \n\
                       worktree /home/u/wt/demo-kb-007\n\
                       HEAD 2222222222222222222222222222222222222222\n\
                       branch refs/heads/feat/demo-kb-007-retries\n";

        let worktrees = parse_worktree_list(listing);

        assert_eq!(
            worktrees,
            [(
                PathBuf::from("/home/u/wt/demo-kb-007"),
                "refs/heads/feat/demo-kb-007-retries".to_owned(),
            )]
        );
    }

    /// One card's key can start or end another's, as `DEMO-13` starts
    /// `DEMO-130` and ends `XDEMO-13`. A match on part of a key
    /// would check a card against the other card's branch and wake its
    /// hub for a rebase its own branch does not need.
    #[test]
    fn is_branch_of_card_needs_whole_key() {
        let cases = [
            ("refs/heads/feat/demo-13-fix", true),
            ("refs/heads/demo-13", true),
            ("refs/heads/demo-13/part-2", true),
            ("refs/heads/feat/demo-130-fix", false),
            ("refs/heads/feat/xdemo-13-fix", false),
        ];

        for (branch, names_card) in cases {
            assert_eq!(is_branch_of_card(branch, "demo-13"), names_card, "{branch}");
        }
    }
}
