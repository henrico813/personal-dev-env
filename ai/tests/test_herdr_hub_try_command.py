"""Behavior tests for the try command in herdr-hub's try-scripts.md."""

import os
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REFERENCE = ROOT / "ai/skills/herdr-hub/references/try-scripts.md"


def run_try_command(home: Path, script: str) -> subprocess.CompletedProcess:
    """Run the reference's try command on pull request 7 with a fake HOME.

    Args:
        home: Stands in for the worker's home; it starts with no
            ``.local/state`` folder, as on a new machine.
        script: The body of ``~/test-pr-7.sh``.

    Returns:
        The finished run of the command, as a worker would start it.
    """
    blocks = re.findall(r"```sh\n(.*?)```", REFERENCE.read_text(), re.S)
    command = next(block for block in blocks if "flock" in block)
    (home / "test-pr-7.sh").write_text(script)
    return subprocess.run(
        ["bash", "-c", command.replace("<n>", "7")],
        env={**os.environ, "HOME": str(home)},
        capture_output=True,
        text=True,
        check=False,
        timeout=60,
    )


class TestTryCommand:
    """The worker's try command runs the script, then its restore."""

    def test_runs_when_lock_folder_is_missing(self, tmp_path: Path) -> None:
        """The command runs on a machine with no ``~/.local/state`` yet.

        Without that folder, flock cannot open its lock file and exits
        66, so no try script would ever run on a new machine.
        """
        script = "echo 'Restore: true'\necho ok\n"

        result = run_try_command(tmp_path, script)

        assert result.returncode == 0, result.stderr
        log = (tmp_path / "test-pr-7.log").read_text().splitlines()
        assert log[-1] == "restore 0"

    def test_runs_only_first_restore_line(self, tmp_path: Path) -> None:
        """Only the first ``Restore:`` line runs.

        Running every ``Restore:`` line could put a wrong build into the
        user's real install.
        """
        first = tmp_path / "first-restored"
        second = tmp_path / "second-restored"
        script = (
            f"echo 'Restore: touch {first}'\necho 'Restore: touch {second}'\n"
        )

        run_try_command(tmp_path, script)

        assert first.exists()
        assert not second.exists()
        log = (tmp_path / "test-pr-7.log").read_text().splitlines()
        assert log[-1] == "restore 0"
