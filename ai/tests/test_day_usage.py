"""Behavior tests for the session-review skill's day usage script."""

import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "ai/skills/session-review/scripts/day_usage.py"


def make_hub(home: Path, steps: list[dict]) -> Path:
    """A stand-in ``hub`` in ``home/bin`` that prints these steps.

    It prints one line per step, as ``hub usage`` does, and saves its
    arguments in the file it returns.
    """
    folder = home / "bin"
    folder.mkdir(parents=True)
    lines = "".join(json.dumps(step) + "\n" for step in steps)
    (folder / "hub.out").write_text(lines)
    script = folder / "hub"
    script.write_text(
        "#!/bin/sh\n"
        f"printf '%s\\n' \"$@\" > '{folder}/hub.args'\n"
        f"cat '{folder}/hub.out'\n"
    )
    script.chmod(0o755)
    return folder / "hub.args"


def make_step(
    session: str, provider: str = "test", model: str = "opus"
) -> dict:
    """A step of 10 uncached tokens, as ``hub usage`` prints it."""
    tokens = {
        "input": 10,
        "output": 0,
        "reasoning": 0,
        "cache_read": 0,
        "cache_write": 0,
    }
    return {
        "session": session,
        "title": "Main",
        "at_ms": 0,
        "provider": provider,
        "model": model,
        "tokens": tokens,
    }


def run_day(home: Path) -> subprocess.CompletedProcess[str]:
    """Run the script for 2026-11-24 with ``home/bin`` first on ``PATH``."""
    path = f"{home / 'bin'}{os.pathsep}/usr/bin{os.pathsep}/bin"
    env = os.environ | {"HOME": str(home), "PATH": path}
    return subprocess.run(
        [sys.executable, str(SCRIPT), "--date", "2026-11-24"],
        env=env,
        capture_output=True,
        text=True,
    )


def test_day_usage_counts_steps_and_sessions(tmp_path: Path) -> None:
    """Ask ``hub usage`` for the given day and count its sessions.

    ``hub`` reads every agent program's steps of one local day. A wrong
    date shows another day's cost, and a session counted once per step
    would hide how many sessions the day had.
    """
    saved = make_hub(
        tmp_path,
        [
            make_step("ses_main"),
            make_step("ses_main"),
            make_step("~/.pi/agent/sessions/--srv-demo--/a.jsonl"),
        ],
    )

    result = run_day(tmp_path)

    assert saved.read_text().splitlines() == ["usage", "--date", "2026-11-24"]
    assert result.stdout.splitlines()[0] == (
        "day 2026-11-24, model steps 3, sessions 2"
    )


def test_day_usage_shows_local_model_free(tmp_path: Path) -> None:
    """List a local model's cost as free, not as unpriced.

    A local model costs nothing; calling it unpriced makes the reader
    think the day's total leaves out real cost.
    """
    make_hub(tmp_path, [make_step("ses_main", "goog", "qwen3.8")])

    result = run_day(tmp_path)

    assert "  goog/qwen3.8 steps 1 tokens read 10 cost free" in (
        result.stdout.splitlines()
    )
