"""Behavior tests for the tech-debt skill's Git history counts."""

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "ai/skills/tech-debt/scripts/count_fix_commits.py"
# Git must not read the user's own config, name or signing setup, or
# the repository of a Git hook that runs the tests.
GIT_ENV = {
    name: value
    for name, value in os.environ.items()
    if not name.startswith("GIT_")
} | {
    "GIT_CONFIG_GLOBAL": os.devnull,
    "GIT_CONFIG_SYSTEM": os.devnull,
    "GIT_AUTHOR_NAME": "Test",
    "GIT_AUTHOR_EMAIL": "test@example.com",
    "GIT_COMMITTER_NAME": "Test",
    "GIT_COMMITTER_EMAIL": "test@example.com",
    "GIT_AUTHOR_DATE": "2026-01-10T12:00:00",
    "GIT_COMMITTER_DATE": "2026-01-10T12:00:00",
}


def run_git(repo: Path, *arguments: str) -> None:
    """Run one Git command in a test repository, and fail when it fails.

    Args:
        repo: The repository folder.
        *arguments: The Git subcommand and its arguments.
    """
    subprocess.run(
        ["git", "-C", str(repo), *arguments],
        env=GIT_ENV,
        check=True,
        capture_output=True,
    )


def make_repository(path: Path, commits: list[tuple[str, list[str]]]) -> Path:
    """A repository with one commit per title, dated 10 January 2026.

    Args:
        path: Folder to create the repository in.
        commits: Each commit's title and the files it changes. A file
            name that starts with ``-`` is deleted instead.

    Returns:
        The repository folder.
    """
    repo = path / "repo"
    repo.mkdir()
    run_git(repo, "init", "--quiet")
    for number, (title, files) in enumerate(commits):
        for name in files:
            if name.startswith("-"):
                (repo / name[1:]).unlink()
            else:
                (repo / name).write_text(f"change {number}\n")
        run_git(repo, "add", "--all")
        run_git(repo, "commit", "--quiet", "-m", title)
    return repo


def count_commits(repo: Path) -> subprocess.CompletedProcess:
    """Run the script on a repository for the whole of January 2026.

    Args:
        repo: The repository folder.
    """
    return subprocess.run(
        [
            sys.executable,
            str(SCRIPT),
            "--repo",
            str(repo),
            "--since",
            "2026-01-01",
            "--until",
            "2026-01-31",
        ],
        # Git must not find a repository above the test's own folder.
        env=GIT_ENV | {"GIT_CEILING_DIRECTORIES": str(repo.parent)},
        capture_output=True,
        text=True,
    )


def read_table(output: str, heading: str) -> list[list[str]]:
    """The rows of one printed table, each split into its columns.

    Args:
        output: Everything the script printed.
        heading: Start of the line that comes before the table.
    """
    lines = output.split(f"\n{heading}", 1)[1].split("\n\n")[0].splitlines()
    return [line.split() for line in lines[2:]]


def test_fix_commits_count_only_fix_titles(tmp_path: Path) -> None:
    """Count a file's fix commits apart from its other commits.

    A file that features change often is not debt. A file that fix
    commits keep returning to is, so the two counts must not mix.
    """
    repo = make_repository(
        tmp_path,
        [
            ("feat: add parser", ["parser.py", "cli.py"]),
            ("fix: parser drops last line", ["parser.py"]),
            ("fix(parser): empty input", ["parser.py"]),
            ("docs: fixture notes", ["cli.py"]),
        ],
    )

    result = count_commits(repo)

    assert result.returncode == 0, result.stderr
    assert "Commits: 4, fix commits: 2" in result.stdout
    assert read_table(result.stdout, "Files in fix commits") == [
        ["2", "3", "parser.py"]
    ]


def test_fix_commits_pair_files_changed_together(tmp_path: Path) -> None:
    """List two files that three commits changed together.

    Two lists that hold one fact show up as a pair that always changes
    together. This table is the only place a worker sees that pair.
    """
    repo = make_repository(
        tmp_path,
        [
            ("feat: first skill", ["README.md", "install_list.txt"]),
            ("feat: second skill", ["README.md", "install_list.txt"]),
            ("feat: third skill", ["README.md", "install_list.txt", "a.py"]),
            ("feat: unrelated", ["a.py"]),
        ],
    )

    result = count_commits(repo)

    assert result.returncode == 0, result.stderr
    assert read_table(result.stdout, "File pairs changed together") == [
        ["3", "3/3", "README.md"],
        ["install_list.txt"],
    ]


def test_fix_commits_skip_sweep_commit_pairs(tmp_path: Path) -> None:
    """Pair no files from a commit that changes more than 20 files.

    A rename or a formatter run touches every file at once. Pairing
    those files would fill the table with pairs that share no fact.
    """
    many_files = [f"module_{number}.py" for number in range(21)]
    repo = make_repository(
        tmp_path,
        [
            ("style: format", many_files),
            ("style: format again", many_files),
            ("style: format once more", many_files),
        ],
    )

    result = count_commits(repo)

    assert result.returncode == 0, result.stderr
    assert "changed together in 3+ commits: 0" in result.stdout


def test_fix_commits_omit_deleted_files(tmp_path: Path) -> None:
    """Leave out a file that the branch no longer has.

    A file that was deleted cannot be cut again. Listing it would send
    a worker after debt that is already gone.
    """
    repo = make_repository(
        tmp_path,
        [
            ("feat: add both", ["old.py", "kept.py"]),
            ("fix: both", ["old.py", "kept.py"]),
            ("refactor: drop old", ["-old.py"]),
        ],
    )

    result = count_commits(repo)

    assert result.returncode == 0, result.stderr
    assert read_table(result.stdout, "Files in fix commits") == [
        ["1", "2", "kept.py"]
    ]


def test_fix_commits_exit_2_outside_repository(tmp_path: Path) -> None:
    """Exit 2 with Git's message when the folder is not a repository.

    A worker given a wrong path must see why, or it would report a
    repository with no fix commits.
    """
    result = count_commits(tmp_path)

    assert result.returncode == 2
    assert "git ls-tree failed" in result.stderr
    assert result.stdout == ""
