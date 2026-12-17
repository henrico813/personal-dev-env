"""Behavior tests for the try command in herdr-hub's try-scripts.md."""

import os
import re
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
REFERENCE = ROOT / "ai/skills/herdr-hub/references/try-scripts.md"


def run_try_command(
    home: Path, script: str
) -> subprocess.CompletedProcess[str]:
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

    @pytest.mark.parametrize(
        ("script", "log_end"),
        [
            pytest.param(
                "echo 'Restore: true'\nexit 3\n",
                ["exit 3", "restore 0"],
                id="script-fails",
            ),
            pytest.param(
                "echo 'Restore: false'\necho ok\n",
                ["exit 0", "restore 1"],
                id="restore-fails",
            ),
            pytest.param("echo ok\n", ["ok", "exit 0"], id="no-restore-line"),
        ],
    )
    def test_log_ends_with_exit_and_restore_codes(
        self, tmp_path: Path, script: str, log_end: list[str]
    ) -> None:
        """The log's last lines give the script's and the restore's codes.

        The worker reports a blocker unless the log ends ``restore 0``.
        So a failed script must still be restored, a failed restore must
        show its code, and a script with no ``Restore:`` line must not
        look restored.
        """
        run_try_command(tmp_path, script)

        log = (tmp_path / "test-pr-7.log").read_text().splitlines()
        assert log[-2:] == log_end

    def test_refuses_rerun_when_log_lacks_restore(
        self, tmp_path: Path
    ) -> None:
        """A rerun stops while the old log does not end ``restore 0``.

        A run cut off after its install leaves the branch's build in place.
        A rerun would back that build up over the user's, so no restore
        could bring the user's build back.
        """
        installed = tmp_path / "installed"
        log_file = tmp_path / "test-pr-7.log"
        log_file.write_text("Restore: cp backup tool\n")
        script = f"echo 'Restore: true'\ntouch {installed}\necho ok\n"

        result = run_try_command(tmp_path, script)

        assert result.returncode != 0
        assert "not restored" in result.stderr
        assert not installed.exists()
        assert log_file.read_text() == "Restore: cp backup tool\n"
