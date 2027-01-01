//! Finds a card's linked worktrees and their unsaved work. No fetch
//! runs, so a branch pushed from elsewhere looks unpushed and its
//! session stays.
//!
//! `list_changed_files` and `read_tree_hash_and_dirty_flag` say what a
//! worktree holds when a worker reports, so no report has to be
//! trusted for it.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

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

/// Returns the full commit ID of `HEAD` in a worktree.
pub(crate) fn read_head_commit(worktree: &Path) -> Result<String, GitError> {
    run_git(worktree, &["rev-parse", "HEAD"])
}

/// True for a commit ID written in full, 40 or 64 hex digits. `HEAD`,
/// a branch name, a short ID and `-x` are not.
pub(crate) fn is_full_commit_id(id: &str) -> bool {
    let is_hex = id.bytes().all(|byte| byte.is_ascii_hexdigit());
    let is_full_length = matches!(id.len(), 40 | 64);
    is_hex && is_full_length
}

/// Returns the tree of COMMIT in the worktree's repository, or `None`
/// when COMMIT is not a full ID, the worktree is gone or the
/// repository lacks that commit. Only a full ID reaches git.
pub(crate) fn find_commit_tree(worktree: &Path, commit: &str) -> Result<Option<String>, GitError> {
    if !is_full_commit_id(commit) {
        return Ok(None);
    }
    if !worktree.is_dir() {
        return Ok(None);
    }
    let as_commit = format!("{commit}^{{commit}}");
    match run_git(worktree, &["rev-parse", "--verify", "--quiet", &as_commit]) {
        Ok(_) => {}
        // `--quiet` makes a missing commit a plain failure.
        Err(GitError::Failed { .. }) => return Ok(None),
        Err(error) => return Err(error),
    }
    run_git(worktree, &["rev-parse", &format!("{commit}^{{tree}}")]).map(Some)
}

/// Tells whether a folder or one of its parents holds `.git`.
fn is_in_repository(folder: &Path) -> bool {
    folder.ancestors().any(|path| path.join(".git").exists())
}

/// Runs git in `folder` and returns what it printed.
fn run_git(folder: &Path, args: &[&str]) -> Result<String, GitError> {
    let output = Command::new("git")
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
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(GitError::Failed {
            folder: folder.to_owned(),
            message: if stderr.is_empty() {
                format!("git ended with {}", output.status)
            } else {
                stderr
            },
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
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
}
