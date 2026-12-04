#!/usr/bin/env python3
"""Count the failures that repeat across OpenCode sessions in a repository.

Usage:
    count_repeated_failures.py --repo PATH [--since DATE] [--until DATE]
        [--db PATH] [--limit N]

Prints two short tables: the failing tests and the error lines that
commands printed. A row is kept only when it was seen in two or more
top-level sessions on two or more days, and rows are sorted by
sessions times days. The database is opened read-only. Exit status 2
means the database is missing or cannot be read.

Start reading at ``main``, then ``collect_failures``.
"""

import argparse
import json
import re
import sqlite3
import sys
from collections import Counter
from collections.abc import Iterator
from dataclasses import dataclass, field
from datetime import date, datetime, timedelta
from pathlib import Path

# The session-review skill reads the same database for token counts.
DEFAULT_DB = Path.home() / ".local/share/opencode/opencode.db"
SHELL_TOOLS = ("shell", "bash")
# Go, pytest and cargo each print a failing test's name in their own way.
FAILING_TEST = re.compile(
    r"^(?:--- FAIL: (\S+)|FAILED (\S+)|test (\S+) \.\.\. FAILED)", re.M
)
ERROR_LINE = re.compile(r"^(?:error(?:\[\w+\])?|fatal|panic): .*", re.M | re.I)
# What a command line may start with before the program that matters.
LEADING_SETUP = re.compile(
    r"""^(?:(?:cd|set)\s+(?:"[^"]*"|'[^']*'|(?:\\.|[^\s;&])+)\s*(?:&&|;|\n)\s*"""
    r"""|\w+=\S*\s+)+"""
)
SEVERAL_PROGRAMS = re.compile(r"[\n;|]|&&|<<|\$\(|`")
COMMIT_HASH = re.compile(r"\b(?=[0-9a-f]*\d)[0-9a-f]{7,40}\b")
MOST_ERRORS_PER_RUN = 5


@dataclass
class Sightings:
    """Where and when one failing test or error line was seen."""

    sessions: set[str] = field(default_factory=set)
    days: set[date] = field(default_factory=set)
    runs: int = 0
    commands: Counter[str] = field(default_factory=Counter)

    def add_sighting(self, session: str, day: date, command: str = "") -> None:
        """Record one more run that showed this failure.

        Args:
            session: ID of the top-level session the run counts for.
            day: Local calendar day of the run.
            command: Name of the command that printed an error line,
                or "" when the line ran several programs.
        """
        self.sessions.add(session)
        self.days.add(day)
        self.runs += 1
        if command:
            self.commands[command] += 1

    def is_repeated(self) -> bool:
        """Return whether two or more sessions saw it on two or more days."""
        return len(self.sessions) >= 2 and len(self.days) >= 2

    def count_cost(self) -> int:
        """Return sessions times days, the number the tables sort by."""
        return len(self.sessions) * len(self.days)


@dataclass
class ShellRun:
    """One shell command an agent ran, with what it printed."""

    session: str
    day: date
    command: str
    workdir: str
    output: str


def main(argv: list[str] | None = None) -> int:
    """Print the repeated failures for the arguments given.

    Args:
        argv: Command-line arguments, or None for ``sys.argv``.

    Returns:
        0 after printing the tables, or 2 when the database cannot be read.
    """
    args = parse_arguments(argv)
    repo = str(Path(args.repo).resolve())
    if not args.db.is_file():
        print(
            f"no OpenCode database at {args.db}; rank from Git history"
            " and code only, and say so in the report",
            file=sys.stderr,
        )
        return 2
    try:
        with open_read_only(args.db) as db:
            counts = collect_failures(db, repo, args.since, args.until)
    except (sqlite3.Error, json.JSONDecodeError) as error:
        print(f"cannot read {args.db}: {error}", file=sys.stderr)
        return 2
    print(f"Sessions in {repo}, {args.since} to {args.until}")
    print(f"Top-level sessions that ran a command: {len(counts.sessions)}")
    print_table("Failing tests", "test", counts.tests, args.limit)
    print_table("Error lines", "error", counts.errors, args.limit)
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
        description="Count failures that repeat across OpenCode sessions."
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
        "--db", type=Path, default=DEFAULT_DB, help="OpenCode database file"
    )
    parser.add_argument(
        "--limit", type=int, default=20, help="rows per table (default: 20)"
    )
    return parser.parse_args(argv)


def open_read_only(path: Path) -> sqlite3.Connection:
    """Open a database so that no query can change it.

    Args:
        path: The database file.

    Returns:
        A connection that refuses writes.
    """
    return sqlite3.connect(f"{path.resolve().as_uri()}?mode=ro", uri=True)


@dataclass
class FailureCounts:
    """Every failure seen in one repository and date range."""

    sessions: set[str] = field(default_factory=set)
    tests: dict[str, Sightings] = field(default_factory=dict)
    errors: dict[str, Sightings] = field(default_factory=dict)


def collect_failures(
    db: sqlite3.Connection, repo: str, since: date, until: date
) -> FailureCounts:
    """Count each failing test and error line seen in a repository.

    A subagent's run counts for the session that started it, so one
    task that fans out to ten subagents counts as one session. Error
    lines count whatever the exit status, since a command piped into
    ``head`` or ``tail`` exits 0 after it failed.

    Args:
        db: Connection to the OpenCode database.
        repo: Absolute path of the repository folder.
        since: First local day to count.
        until: Last local day to count.

    Returns:
        The sightings of each test and error line, keyed by its text.
    """
    counts = FailureCounts()
    for run in read_shell_runs(db, repo, since, until):
        counts.sessions.add(run.session)
        for test in find_failing_tests(run.output):
            counts.tests.setdefault(test, Sightings()).add_sighting(
                run.session, run.day
            )
        name = name_command(run.command)
        for error in find_error_lines(run.output, repo):
            counts.errors.setdefault(error, Sightings()).add_sighting(
                run.session, run.day, name
            )
    return counts


def read_shell_runs(
    db: sqlite3.Connection, repo: str, since: date, until: date
) -> Iterator[ShellRun]:
    """Yield each shell command that sessions ran in a repository.

    A run is in the repository when its session's folder or its own
    working folder is inside it, or when its command names the
    repository's path. Many sessions start elsewhere and ``cd`` in.

    Args:
        db: Connection to the OpenCode database.
        repo: Absolute path of the repository folder.
        since: First local day to read.
        until: Last local day to read.

    Yields:
        One run per shell tool call, with its top-level session.
    """
    parents, folders = {}, {}
    for session, parent, folder in db.execute(
        "select id, parent_id, directory from session_v2"
    ):
        parents[session] = parent
        folders[session] = folder or ""
    first = datetime.combine(since, datetime.min.time())
    last = datetime.combine(until + timedelta(days=1), datetime.min.time())
    rows = db.execute(
        "select session_id, time_created, data from session_message"
        " where type = 'assistant'"
        " and time_created >= ? and time_created < ?",
        (int(first.timestamp() * 1000), int(last.timestamp() * 1000)),
    )
    for session, created, data in rows:
        session_in_repo = is_inside(folders.get(session, ""), repo)
        for part in json.loads(data).get("content") or []:
            run = read_shell_part(part)
            if run is None:
                continue
            if not (
                session_in_repo
                or is_inside(run.workdir, repo)
                or repo in run.command
            ):
                continue
            run.session = find_top_session(session, parents)
            run.day = datetime.fromtimestamp(created / 1000).date()
            yield run


def read_shell_part(part: object) -> ShellRun | None:
    """Turn one part of an assistant message into a shell run.

    Args:
        part: One item of the message's ``content`` list.

    Returns:
        The run without its session and day, or None when the part is
        not a shell tool call.
    """
    if not isinstance(part, dict) or part.get("type") != "tool":
        return None
    if part.get("name") not in SHELL_TOOLS:
        return None
    state = part.get("state")
    state = state if isinstance(state, dict) else {}
    tool_input = state.get("input")
    tool_input = tool_input if isinstance(tool_input, dict) else {}
    texts = [
        item.get("text") or ""
        for item in state.get("content") or []
        if isinstance(item, dict)
    ]
    return ShellRun(
        session="",
        day=date.min,
        command=str(tool_input.get("command") or ""),
        workdir=str(tool_input.get("workdir") or ""),
        output="".join(texts),
    )


def is_inside(folder: str, repo: str) -> bool:
    """Return whether a folder is the repository or lies below it.

    Args:
        folder: Absolute path of the folder to place.
        repo: Absolute path of the repository folder.
    """
    return folder == repo or folder.startswith(repo + "/")


def find_top_session(session: str, parents: dict[str, str | None]) -> str:
    """Return the session that started a chain of subagents.

    Args:
        session: ID of a session, top-level or subagent.
        parents: Each session's parent ID, or None for a top-level one.
    """
    seen = {session}
    while (parent := parents.get(session)) and parent not in seen:
        seen.add(parent)
        session = parent
    return session


def find_failing_tests(output: str) -> set[str]:
    """Return the names of the tests a command's output reports as failed.

    Args:
        output: Everything the command printed.
    """
    return {
        next(name for name in match.groups() if name)
        for match in FAILING_TEST.finditer(output)
    }


def name_command(command: str) -> str:
    """Return the program and subcommand a command line starts with.

    For example, ``cd repo && FOO=1 go test ./...`` gives ``go test``,
    and ``pytest ai/tests -q`` gives ``pytest``. A line that runs
    several programs gives "", since its exit status does not say
    which of them failed.

    Args:
        command: The whole command line an agent ran.
    """
    single = LEADING_SETUP.sub("", command.strip())
    words = single.split()
    if not words or SEVERAL_PROGRAMS.search(single):
        return ""
    program = Path(words[0]).name
    if len(words) > 1 and re.fullmatch(r"[a-z][\w-]*", words[1]):
        return f"{program} {words[1]}"
    return program


def find_error_lines(output: str, repo: str) -> list[str]:
    """Return a command's error lines, without what varies per run.

    Paths, commit hashes and numbers are replaced, so the same error
    from two folders, or about two line numbers, counts as one.

    Args:
        output: Everything the command printed.
        repo: Absolute path of the repository folder.

    Returns:
        Up to ``MOST_ERRORS_PER_RUN`` different lines, each cut to 70
        characters, in the order printed.
    """
    lines: list[str] = []
    for match in ERROR_LINE.finditer(output):
        line = match.group(0).replace(repo, ".")
        line = re.sub(r"(?<![\w.])/[\w./-]+", "<path>", line)
        line = COMMIT_HASH.sub("<hash>", line)
        line = re.sub(r"\d+", "N", line)[:70].rstrip()
        if line not in lines:
            lines.append(line)
        if len(lines) == MOST_ERRORS_PER_RUN:
            break
    return lines


def print_table(
    title: str, column: str, sightings: dict[str, Sightings], limit: int
) -> None:
    """Print the repeated rows of one table, highest cost first.

    Args:
        title: Heading printed above the table.
        column: Name of the column that holds each row's key.
        sightings: Each failure's sightings, keyed by its name.
        limit: Most rows to print.
    """
    repeated = sorted(
        (
            (name, seen)
            for name, seen in sightings.items()
            if seen.is_repeated()
        ),
        key=lambda item: (-item[1].count_cost(), -item[1].runs, item[0]),
    )
    print()
    print(
        f"{title} in 2+ sessions on 2+ days: {len(repeated)},"
        f" showing {min(limit, len(repeated))}"
    )
    if not repeated:
        return
    heading = f"sessions  days  runs  first       last        {column}"
    if any(seen.commands for _, seen in repeated[:limit]):
        heading += " | most common command"
    print(heading)
    for name, seen in repeated[:limit]:
        line = (
            f"{len(seen.sessions):8}  {len(seen.days):4}  {seen.runs:4}"
            f"  {min(seen.days)}  {max(seen.days)}  {name}"
        )
        if seen.commands:
            line += f" | {seen.commands.most_common(1)[0][0]}"
        print(line)


if __name__ == "__main__":
    sys.exit(main())
