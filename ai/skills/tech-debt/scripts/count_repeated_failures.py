#!/usr/bin/env python3
"""Count the failures that repeat across OpenCode sessions in a repository.

Usage:
    count_repeated_failures.py --repo PATH [--since DATE] [--until DATE]
        [--db PATH] [--limit N] [--program NAME]...

Prints three short tables: the failing tests, the error lines that
the repository's own code printed, and the error lines of every other
command. A command such as ``git fetch origin`` that an agent typed by
hand is not the repository's code, so its errors go in the last table.
A row is kept only when it was seen in two or more top-level sessions
on two or more days, and rows are sorted by sessions times days. The
database is opened read-only. Exit status 2 means the database is
missing or cannot be read.

Start reading at ``main``, then ``collect_failures`` and
``is_repository_program``.
"""

import argparse
import json
import re
import sqlite3
import subprocess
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
PROGRAM_BREAK = re.compile(r"\|\||&&|[;|\n]")
# These build or test the code of the folder they run in.
BUILD_AND_TEST_PROGRAMS = frozenset(
    {"cargo", "go", "just", "make", "nox", "npm", "pnpm", "pytest", "tox"}
)
# These run the file or program that one of their arguments names.
LAUNCHERS = frozenset(
    {"bash", "node", "python", "python3", "sh", "uv", "uvx", "zsh"}
)
TOML_SETTING = re.compile(r"""["']?([\w.-]+)["']?\s*=\s*["']([^"']*)""")
WRAPPERS = frozenset({"env", "nohup", "setsid", "time", "timeout"})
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
                or "" when the line does not say which program did.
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


@dataclass(frozen=True)
class OwnPrograms:
    """What tells that a command runs the repository's own code."""

    # Each tracked file, as its path from the repository's top folder.
    files: frozenset[str] = frozenset()
    # Programs run by a bare name, such as the repository's installed CLI.
    names: frozenset[str] = frozenset()

    def is_tracked_file(self, word: str) -> bool:
        """Return whether a command word is the path of a tracked file.

        A path from another checkout of the repository counts too, such
        as ``/work/copy/ci/scan`` for the file ``ci/scan``. A bare name
        such as ``scan`` does not, since the shell would look it up on
        ``PATH``.

        Args:
            word: One word of a command line.
        """
        parts = word.strip("\"'").removeprefix("./").split("/")
        if len(parts) < 2 and not word.startswith("./"):
            return False
        return any(
            "/".join(parts[start:]) in self.files
            for start in range(len(parts))
        )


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
    files = list_tracked_files(repo)
    names = find_built_programs(repo, files) | frozenset(args.program)
    own = OwnPrograms(files, names)
    try:
        with open_read_only(args.db) as db:
            counts = collect_failures(db, repo, args.since, args.until, own)
    except (sqlite3.Error, json.JSONDecodeError) as error:
        print(f"cannot read {args.db}: {error}", file=sys.stderr)
        return 2
    print(f"Sessions in {repo}, {args.since} to {args.until}")
    print(f"Top-level sessions that ran a command: {len(counts.sessions)}")
    print(
        "Programs counted as the repository's own, besides its files"
        f" and build and test commands: {', '.join(sorted(names)) or 'none'}"
    )
    print_table("Failing tests", "test", counts.tests, args.limit)
    print_table(
        "Error lines from the repository's code",
        "error",
        counts.errors,
        args.limit,
    )
    print_table(
        "Error lines from other commands",
        "error",
        counts.other_errors,
        args.limit,
        note="Not debt to rank, unless a file of the repository runs"
        " the command.",
    )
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
    parser.add_argument(
        "--program",
        action="append",
        default=[],
        metavar="NAME",
        help="installed program that the repository builds (repeatable)",
    )
    return parser.parse_args(argv)


def list_tracked_files(repo: str) -> frozenset[str]:
    """Return the paths of the files that Git tracks in a repository.

    Args:
        repo: Absolute path of the repository folder.

    Returns:
        Each path from the top folder, or an empty set, with a note on
        stderr, when Git cannot list them.
    """
    try:
        listing = subprocess.run(
            ["git", "-C", repo, "ls-files", "-z"],
            capture_output=True,
            text=True,
            check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        print(
            f"git cannot list the files of {repo}; a script of the"
            " repository will not count as its own code",
            file=sys.stderr,
        )
        return frozenset()
    return frozenset(filter(None, listing.stdout.split("\0")))


def open_read_only(path: Path) -> sqlite3.Connection:
    """Open a database so that no query can change it.

    Args:
        path: The database file.

    Returns:
        A connection that refuses writes.
    """
    return sqlite3.connect(f"{path.resolve().as_uri()}?mode=ro", uri=True)


def find_built_programs(repo: str, files: frozenset[str]) -> frozenset[str]:
    """Return the names of the programs that a repository's manifests build.

    An agent runs such a program by its bare name once it is installed,
    so no path ties the command to the repository. The names come from
    each ``Cargo.toml`` package and binary, each ``go.mod`` module and
    ``cmd`` folder, and each ``pyproject.toml`` script. A manifest that
    cannot be read adds no name.

    Args:
        repo: Absolute path of the repository folder.
        files: Each tracked file, as its path from the top folder.
    """
    names: set[str] = set()
    for file in files:
        parts = file.split("/")
        if "cmd" in parts[:-2]:
            names.add(parts[parts.index("cmd") + 1])
        if parts[-1] not in ("Cargo.toml", "go.mod", "pyproject.toml"):
            continue
        try:
            text = Path(repo, file).read_text(encoding="utf-8")
        except (OSError, ValueError):
            continue
        if parts[-1] == "go.mod":
            module = re.search(r"^module\s+(\S+)", text, re.M)
            names.update([module[1].split("/")[-1]] if module else [])
            continue
        # The lowest Python this runs on has no TOML reader.
        section = ""
        for line in text.splitlines():
            if line.startswith("["):
                section = line.strip("[] ")
            elif setting := TOML_SETTING.match(line):
                key, value = setting.groups()
                if section in ("package", "bin") and key == "name":
                    names.add(value)
                if section == "project.scripts":
                    names.add(key)
    return frozenset(names)


@dataclass
class FailureCounts:
    """Every failure seen in one repository and date range."""

    sessions: set[str] = field(default_factory=set)
    tests: dict[str, Sightings] = field(default_factory=dict)
    errors: dict[str, Sightings] = field(default_factory=dict)
    other_errors: dict[str, Sightings] = field(default_factory=dict)


def collect_failures(
    db: sqlite3.Connection,
    repo: str,
    since: date,
    until: date,
    own: OwnPrograms,
) -> FailureCounts:
    """Count each failing test and error line seen in a repository.

    An error line counts for the repository only when its command line
    ran the repository's code. Every other error line is kept apart,
    since no change to the repository's code would have prevented it.
    So is a ``fatal:`` line of a command line that also runs ``git``
    itself, such as ``git fetch origin && make test``.

    A subagent's run counts for the session that started it, so one
    task that fans out to ten subagents counts as one session. Error
    lines count whatever the exit status, since a command piped into
    ``head`` or ``tail`` exits 0 after it failed.

    Args:
        db: Connection to the OpenCode database.
        repo: Absolute path of the repository folder.
        since: First local day to count.
        until: Last local day to count.
        own: The repository's tracked files and installed programs.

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
        programs = split_programs(run.command)
        own_programs = [
            words for words in programs if is_repository_program(words, own)
        ]
        types_git = any(Path(words[0]).name == "git" for words in programs)
        for error in find_error_lines(run.output, repo):
            # Git starts its own errors with this word.
            from_typed_git = types_git and error.lower().startswith("fatal:")
            if own_programs and not from_typed_git:
                # Name the program that makes the line the repository's.
                counts.errors.setdefault(error, Sightings()).add_sighting(
                    run.session,
                    run.day,
                    name_command(" ".join(own_programs[0])),
                )
                continue
            counts.other_errors.setdefault(error, Sightings()).add_sighting(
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


def split_programs(command: str) -> list[list[str]]:
    """Return the words of each program that a command line runs.

    For example, ``cd repo && FOO=1 timeout 60 cargo test | tail`` gives
    ``cd repo``, ``cargo test`` and ``tail``, each as a list of words.
    The split is on shell operators only, so the words of a quoted
    string or a here-document can come out as programs too.

    Args:
        command: The whole command line an agent ran.
    """
    programs = []
    for program in PROGRAM_BREAK.split(command):
        words = [
            word
            for word in program.split()
            if not re.match(r"\w+=", word)
            and not word.isdigit()
            and Path(word).name not in WRAPPERS
        ]
        if words:
            programs.append(words)
    return programs


def is_repository_program(words: list[str], own: OwnPrograms) -> bool:
    """Return whether one program of a command line is the repository's.

    Args:
        words: The program and its arguments.
        own: The repository's tracked files and installed programs.
    """
    name = Path(words[0]).name
    if name in BUILD_AND_TEST_PROGRAMS or name in own.names:
        return True
    if name in LAUNCHERS:
        return any(
            word in BUILD_AND_TEST_PROGRAMS or own.is_tracked_file(word)
            for word in words[1:]
        )
    return own.is_tracked_file(words[0])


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
    title: str,
    column: str,
    sightings: dict[str, Sightings],
    limit: int,
    note: str = "",
) -> None:
    """Print the repeated rows of one table, highest cost first.

    Args:
        title: Heading printed above the table.
        column: Name of the column that holds each row's key.
        sightings: Each failure's sightings, keyed by its name.
        limit: Most rows to print.
        note: A line printed under the heading, on how to read the table.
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
    if note:
        print(note)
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
