"""Behavior tests for the tech-debt skill's session failure counts."""

import json
import sqlite3
import subprocess
import sys
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "ai/skills/tech-debt/scripts/count_repeated_failures.py"
REPO = "/srv/repo"
FAILING_GO_TEST = "--- FAIL: TestRendersProfile (0.01s)\n"


def make_run(
    session: str,
    day: int,
    output: str,
    command: str = "go test ./...",
    parent: str | None = None,
    folder: str = REPO,
) -> dict:
    """One shell command that a session ran on a day of January 2026.

    Args:
        session: ID of the session that ran the command.
        day: Day of the month the command ran, at local noon.
        output: What the command printed.
        command: The command line.
        parent: ID of the session that started this one as a subagent.
        folder: Folder the session started in.
    """
    return {
        "session": session,
        "parent": parent,
        "folder": folder,
        "time": datetime(2026, 1, day, 12).timestamp() * 1000,
        "command": command,
        "output": output,
    }


def write_database(path: Path, runs: list[dict]) -> Path:
    """An OpenCode database that holds the given shell commands.

    Args:
        path: Folder to create the database in.
        runs: Commands from ``make_run``, one assistant message each.

    Returns:
        The database file.
    """
    file = path / "opencode.db"
    with sqlite3.connect(file) as db:
        db.execute("create table session_v2 (id, parent_id, directory)")
        db.execute(
            "create table session_message"
            " (session_id, type, time_created, data)"
        )
        for run in runs:
            db.execute(
                "insert into session_v2 select ?, ?, ? where not exists"
                " (select 1 from session_v2 where id = ?)",
                (run["session"], run["parent"], run["folder"], run["session"]),
            )
            part = {
                "type": "tool",
                "name": "shell",
                "state": {
                    "input": {"command": run["command"]},
                    "content": [{"type": "text", "text": run["output"]}],
                    "metadata": {"exit": 1},
                },
            }
            db.execute(
                "insert into session_message values (?, 'assistant', ?, ?)",
                (run["session"], run["time"], json.dumps({"content": [part]})),
            )
    return file


def count_failures(database: Path, *extra: str) -> subprocess.CompletedProcess:
    """Run the script on a database for the whole of January 2026.

    Args:
        database: The database file to read.
        *extra: More command-line arguments.
    """
    return subprocess.run(
        [
            sys.executable,
            str(SCRIPT),
            "--repo",
            REPO,
            "--db",
            str(database),
            "--since",
            "2026-01-01",
            "--until",
            "2026-01-31",
            *extra,
        ],
        capture_output=True,
        text=True,
    )


def find_row(output: str, key: str) -> list[str]:
    """The counts and dates of the table row that names a key.

    Args:
        output: Everything the script printed.
        key: A test name or error line.

    Returns:
        The sessions, days, runs, first day and last day as printed,
        or an empty list without such a row.
    """
    for line in output.splitlines():
        if key in line and line.split()[0].isdigit():
            return line.split()[:5]
    return []


def test_repeated_failures_count_subagent_for_parent(tmp_path: Path) -> None:
    """Count a subagent's failure for the session that started it.

    One task often fans out to many subagents that all hit the same
    failing test. Counted one by one, they would rank a failure that
    cost one session above one that cost many.
    """
    database = write_database(
        tmp_path,
        [
            make_run("ses_a", 5, FAILING_GO_TEST),
            make_run("ses_a_sub1", 5, FAILING_GO_TEST, parent="ses_a"),
            make_run("ses_a_sub2", 5, FAILING_GO_TEST, parent="ses_a"),
            make_run("ses_b", 6, FAILING_GO_TEST),
        ],
    )

    result = count_failures(database)

    assert result.returncode == 0, result.stderr
    assert find_row(result.stdout, "TestRendersProfile") == [
        "2",
        "2",
        "4",
        "2026-01-05",
        "2026-01-06",
    ]


def test_repeated_failures_need_sessions_and_days(tmp_path: Path) -> None:
    """List a failure only when sessions and days both repeat.

    A test that one session broke and fixed, or that failed all through
    one bad afternoon, is ordinary work. Listing it would bury the
    failures that keep coming back.
    """
    database = write_database(
        tmp_path,
        [
            make_run("ses_a", 5, "FAILED tests/test_one.py::test_session\n"),
            make_run("ses_a", 6, "FAILED tests/test_one.py::test_session\n"),
            make_run("ses_b", 7, "FAILED tests/test_one.py::test_day\n"),
            make_run("ses_c", 7, "FAILED tests/test_one.py::test_day\n"),
        ],
    )

    result = count_failures(database)

    assert result.returncode == 0, result.stderr
    assert "Failing tests in 2+ sessions on 2+ days: 0" in result.stdout
    assert "test_one.py" not in result.stdout


def test_repeated_failures_include_runs_naming_repository(
    tmp_path: Path,
) -> None:
    """Count a session started elsewhere whose command names the repository.

    Many sessions start in another folder and ``cd`` into the
    repository. Leaving them out would hide most of the history, and
    counting their commands in other repositories would add failures
    that this repository did not cause.
    """
    database = write_database(
        tmp_path,
        [
            make_run("ses_a", 5, FAILING_GO_TEST),
            make_run(
                "ses_b",
                6,
                FAILING_GO_TEST,
                command=f"cd {REPO} && go test ./...",
                folder="/elsewhere",
            ),
            make_run(
                "ses_c",
                7,
                FAILING_GO_TEST,
                command="cd /other/repo && go test ./...",
                folder="/elsewhere",
            ),
        ],
    )

    result = count_failures(database)

    assert find_row(result.stdout, "TestRendersProfile")[:3] == ["2", "2", "2"]


def test_repeated_failures_skip_runs_outside_dates(tmp_path: Path) -> None:
    """Count the first and last day asked for, and no day outside them.

    The date range is how a session checks that a failure is recent. A
    run from outside it would keep an old, fixed failure in the table,
    and losing the last day would hide the newest runs.
    """
    database = write_database(
        tmp_path,
        [
            make_run("ses_a", 5, FAILING_GO_TEST),
            make_run("ses_b", 6, FAILING_GO_TEST),
            make_run("ses_c", 19, FAILING_GO_TEST),
            make_run("ses_d", 20, FAILING_GO_TEST),
        ],
    )

    result = count_failures(
        database, "--since", "2026-01-06", "--until", "2026-01-19"
    )

    assert find_row(result.stdout, "TestRendersProfile") == [
        "2",
        "2",
        "2",
        "2026-01-06",
        "2026-01-19",
    ]


def test_repeated_failures_merge_errors_across_paths(
    tmp_path: Path,
) -> None:
    """Count one error line once when only its path and numbers differ.

    Sessions work in different worktrees and scratch folders, so the
    same error names a different path each time. Counted apart, no row
    would reach two sessions and the error would never be listed.
    """
    database = write_database(
        tmp_path,
        [
            make_run("ses_a", 5, "error: cannot open /tmp/copy1/main.go:12\n"),
            make_run("ses_b", 6, "error: cannot open /tmp/copy2/main.go:40\n"),
        ],
    )

    result = count_failures(database)

    row = find_row(result.stdout, "error: cannot open <path>")
    assert row[:3] == ["2", "2", "2"]


def test_repeated_failures_exit_2_without_database(tmp_path: Path) -> None:
    """Exit 2 and say what to do when there is no session database.

    A worker must learn that session history is missing, or it would
    report that no failure repeats.
    """
    result = count_failures(tmp_path / "missing.db")

    assert result.returncode == 2
    assert "no OpenCode database" in result.stderr
    assert result.stdout == ""
