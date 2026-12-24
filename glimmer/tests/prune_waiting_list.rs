//! Kept apart from the other tests, since every test in one process shares
//! one waiting list. Another test's add checks each listed worktree in two
//! steps, and could drop this test's worktree if the drive came back between them.

mod common;

use std::fs;

use common::{TempFolder, find_waiting_worktrees, run_git, use_test_waiting_list};
use glimmer::shared::review_session::add_to_waiting_list;

/// `add_to_waiting_list` must drop a removed worktree but keep one it cannot reach while another worktree adds itself.
/// Otherwise the list would fill with removed worktrees, or a worktree on a drive that is not mounted would leave Ctrl+b e for good.
#[test]
fn add_to_waiting_list_prunes_only_removed() {
    use_test_waiting_list();
    let folder = TempFolder::new();
    run_git(folder.path(), &["init", "--quiet", "drive/first"]);
    run_git(folder.path(), &["init", "--quiet", "removed"]);
    run_git(folder.path(), &["init", "--quiet", "second"]);
    let drive = folder.path().join("drive");
    let removed = folder.path().join("removed");
    add_to_waiting_list(&drive.join("first")).unwrap();
    add_to_waiting_list(&removed).unwrap();

    // The drive is out of reach and the other worktree is removed while the second adds itself.
    let away = folder.path().join("away");
    fs::rename(&drive, &away).unwrap();
    fs::remove_dir_all(&removed).unwrap();
    add_to_waiting_list(&folder.path().join("second")).unwrap();

    // The drive comes back, and a new checkout takes the removed worktree's folder.
    fs::rename(&away, &drive).unwrap();
    run_git(folder.path(), &["init", "--quiet", "removed"]);

    let real_folder = fs::canonicalize(folder.path()).unwrap();
    assert_eq!(
        find_waiting_worktrees(folder.path()),
        [real_folder.join("drive/first"), real_folder.join("second")]
    );
}
