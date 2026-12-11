#!/usr/bin/env python3
"""Count fix commits per file, and the file pairs that change together.

Usage:
    count_fix_commits.py --repo PATH [--since DATE] [--until DATE]
        [--rev REV] [--fix-pattern REGEX] [--limit N]

Prints two short tables from the Git history of ``REV``. The first
lists the files that the most fix commits changed. The second lists
the pairs of files that the most commits changed together, which
often hold two copies of one fact. Files that ``REV`` no longer has
are left out. Exit status 2 means Git could not read the history.

Start reading at ``main``, then ``count_changes``.
"""

import argparse
import re
import subprocess
import sys
from collections import Counter
from dataclasses import dataclass, field
from datetime import date, timedelta
from itertools import combinations

# A commit that changes more files than this is a rename or a sweep,
# and would pair every file with every other.
MOST_FILES_IN_PAIRED_COMMIT = 20
LEAST_COMMITS_FOR_PAIR = 3
SUBJECT_MARK = "\x01"


@dataclass
class ChangeCounts:
    """How often each file, and each pair of files, changed."""

    commits: int = 0
    fix_commits: int = 0
    changes: Counter[str] = field(default_factory=Counter)
    fixes: Counter[str] = field(default_factory=Counter)
    pairs: Counter[tuple[str, str]] = field(default_factory=Counter)


def main(argv: list[str] | None = None) -> int:
    """Print the fix-commit and pair tables for the arguments given.

    Args:
        argv: Command-line arguments, or None for ``sys.argv``.

    Returns:
        0 after printing the tables, or 2 when Git cannot read the history.
    """
    args = parse_arguments(argv)
    try:
        fix_pattern = re.compile(args.fix_pattern, re.I)
    except re.error as error:
        print(f"bad --fix-pattern: {error}", file=sys.stderr)
        return 2
    try:
        live_files = set(
            run_git(args.repo, "ls-tree", "-r", "--name-only", args.rev)
        )
        log = run_git(
            args.repo,
            "log",
            "--no-merges",
            f"--since={args.since} 00:00",
            f"--until={args.until + timedelta(days=1)} 00:00",
            f"--format={SUBJECT_MARK}%s",
            "--name-only",
            args.rev,
        )
    except GitError as error:
        print(error, file=sys.stderr)
        return 2
    counts = count_changes(log, fix_pattern, live_files)
    print(f"Git history of {args.rev}, {args.since} to {args.until}")
    print(f"Commits: {counts.commits}, fix commits: {counts.fix_commits}")
    print_fix_table(counts, args.limit)
    print_pair_table(counts, args.limit)
    return 0


def parse_arguments(argv: list[str] | None) -> argparse.Namespace:
    """Read the command line, with the last 30 days as the default range.

    Args:
        argv: Command-line arguments, or None for ``sys.argv``.

    Returns:
        The parsed arguments, with ``since`` and ``until`` as dates.
    """
    today = date.today()
    parser = argparse.ArgumentParser(
        description="Count fix commits per file and files changed together."
    )
    parser.add_argument("--repo", required=True, help="repository folder")
    parser.add_argument(
        "--since",
        type=date.fromisoformat,
        default=today - timedelta(days=30),
        help="first day, as YYYY-MM-DD (default: 30 days ago)",
    )
    parser.add_argument(
        "--until",
        type=date.fromisoformat,
        default=today,
        help="last day, as YYYY-MM-DD (default: today)",
    )
    parser.add_argument(
        "--rev",
        default="HEAD",
        help="branch or commit to read (default: HEAD)",
    )
    parser.add_argument(
        "--fix-pattern",
        default=r"^(fix|revert)\b",
        help="regex a fix commit's title matches (default: ^(fix|revert)\\b)",
    )
    parser.add_argument(
        "--limit", type=int, default=15, help="rows per table (default: 15)"
    )
    return parser.parse_args(argv)


class GitError(Exception):
    """Git refused a command; the message is what it printed."""


def run_git(repo: str, *arguments: str) -> list[str]:
    """Run one Git command in a repository and return its output lines.

    Args:
        repo: The repository folder.
        *arguments: The Git subcommand and its arguments.

    Returns:
        The lines Git printed, with paths left unquoted.

    Raises:
        GitError: Git is not installed, or it exited non-zero.
    """
    command = ["git", "-C", repo, "-c", "core.quotePath=false", *arguments]
    try:
        result = subprocess.run(
            command, capture_output=True, text=True, check=False
        )
    except FileNotFoundError as error:
        raise GitError("git is not installed") from error
    if result.returncode != 0:
        raise GitError(
            f"git {arguments[0]} failed in {repo}: {result.stderr.strip()}"
        )
    return result.stdout.splitlines()


def count_changes(
    log: list[str], fix_pattern: re.Pattern[str], live_files: set[str]
) -> ChangeCounts:
    """Count the files and pairs that the commits of a Git log changed.

    Args:
        log: Lines of ``git log --name-only``, where each commit's
            title line starts with ``SUBJECT_MARK``.
        fix_pattern: Matches the title of a fix commit.
        live_files: Files that still exist, the only ones counted.

    Returns:
        The counts over every commit in the log.
    """
    counts = ChangeCounts()
    for title, files in split_commits(log):
        files = sorted(set(files) & live_files)
        counts.commits += 1
        counts.changes.update(files)
        if fix_pattern.search(title):
            counts.fix_commits += 1
            counts.fixes.update(files)
        if len(files) <= MOST_FILES_IN_PAIRED_COMMIT:
            counts.pairs.update(combinations(files, 2))
    return counts


def split_commits(log: list[str]) -> list[tuple[str, list[str]]]:
    """Group the lines of a Git log into one title and file list per commit.

    Args:
        log: Lines of ``git log --name-only``, where each commit's
            title line starts with ``SUBJECT_MARK``.
    """
    commits: list[tuple[str, list[str]]] = []
    for line in log:
        if line.startswith(SUBJECT_MARK):
            commits.append((line[len(SUBJECT_MARK) :], []))
        elif line and commits:
            commits[-1][1].append(line)
    return commits


def print_fix_table(counts: ChangeCounts, limit: int) -> None:
    """Print the files that the most fix commits changed.

    Args:
        counts: The counts over the history.
        limit: Most rows to print.
    """
    rows = sorted(counts.fixes.items(), key=lambda item: (-item[1], item[0]))
    print()
    print(
        f"Files in fix commits: {len(rows)}, showing {min(limit, len(rows))}"
    )
    if not rows:
        return
    print("fixes  commits  file")
    for path, fixes in rows[:limit]:
        print(f"{fixes:5}  {counts.changes[path]:7}  {path}")


def print_pair_table(counts: ChangeCounts, limit: int) -> None:
    """Print the pairs of files that the most commits changed together.

    Args:
        counts: The counts over the history.
        limit: Most rows to print.
    """
    rows = sorted(
        (
            (pair, together)
            for pair, together in counts.pairs.items()
            if together >= LEAST_COMMITS_FOR_PAIR
        ),
        key=lambda item: (-item[1], item[0]),
    )
    print()
    print(
        f"File pairs changed together in {LEAST_COMMITS_FOR_PAIR}+ commits:"
        f" {len(rows)}, showing {min(limit, len(rows))}"
    )
    if not rows:
        return
    print("together  commits of each  pair")
    for (first, second), together in rows[:limit]:
        each = f"{counts.changes[first]}/{counts.changes[second]}"
        print(f"{together:8}  {each:15}  {first}")
        print(f"{'':8}  {'':15}  {second}")


if __name__ == "__main__":
    sys.exit(main())
