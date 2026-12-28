"""Read the sessions of any agent program through ``hub``.

``hub transcript`` and ``hub usage`` read OpenCode's database and Pi's
session files through one adapter per program, so these scripts read
no program's session files.
"""

import json
import subprocess
from datetime import date

from usage_cost import Usage


class HubError(Exception):
    """``hub`` is missing or failed; the message says why."""


def read_transcript(session: str | None, program: str | None = None) -> dict:
    """Return one session as ``hub transcript`` prints it.

    Args:
        session: Session ID, or None for the session this runs in.
        program: The session's program, such as ``pi``, or None to let
            ``hub`` tell it from the ID.

    Returns:
        The session with its ``entries`` and ``subagents``.

    Raises:
        HubError: ``hub`` is missing or found no such session.
    """
    args = ["transcript"] + (["--session", session] if session else [])
    args += ["--program", program] if program else []
    return json.loads(run_hub(args))


def list_day_usage(day: date) -> list[Usage]:
    """Return every model step that ``hub usage`` prints for ``day``.

    Raises:
        HubError: ``hub`` is missing or cannot read a program.
    """
    steps = [
        json.loads(line)
        for line in run_hub(["usage", "--date", day.isoformat()]).splitlines()
    ]
    return [
        read_step_usage(step, step["session"], step["title"] or "")
        for step in steps
    ]


def read_step_usage(step: dict, session: str = "", title: str = "") -> Usage:
    """Turn one model step from ``hub`` into a ``Usage`` row.

    Args:
        step: A reply of a transcript, or one line of ``hub usage``.
        session: Session ID the step belongs to.
        title: That session's title.

    Returns:
        The step's tokens, with reasoning counted as output.
    """
    tokens = step["tokens"]
    return Usage(
        provider=step["provider"],
        model=step["model"],
        tokens={
            "cache write": tokens["cache_write"],
            "cache read": tokens["cache_read"],
            "uncached": tokens["input"],
            "output": tokens["output"] + tokens["reasoning"],
        },
        session=session,
        title=title,
    )


def run_hub(args: list[str]) -> str:
    """Run ``hub`` with ``args`` and return what it printed.

    Raises:
        HubError: ``hub`` is not installed, or it exited non-zero, with
            its own reason.
    """
    try:
        done = subprocess.run(
            ["hub", *args], capture_output=True, text=True, check=False
        )
    except FileNotFoundError as error:
        raise HubError(
            "hub is not installed; a full pde-installer install adds it"
        ) from error
    if done.returncode != 0:
        raise HubError(
            done.stderr.strip() or f"hub {args[0]} exited {done.returncode}"
        )
    return done.stdout
