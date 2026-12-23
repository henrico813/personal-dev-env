"""Tests for the script that installs apt packages on a CI runner."""

import os
import stat
import subprocess
import tempfile
import unittest

SCRIPT = os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "..",
    "install-apt-packages",
)

# Stands in for sudo. It records each command and fails the one named in
# FAIL_COMMAND, such as "update".
FAKE_SUDO = """#!/usr/bin/env bash
printf '%s\\n' "$*" >> "$SUDO_LOG"
if [ "$2" = "${FAIL_COMMAND:-}" ]; then exit 100; fi
"""


class TestInstallAptPackages(unittest.TestCase):
    """The script as a CI job runs it, with a fake sudo in front."""

    def run_script(self, arguments, fail_command="", has_sources=True):
        """Return the exit code and the commands the script gave sudo.

        Args:
            arguments: The script's arguments.
            fail_command: The apt-get command the fake sudo fails.
            has_sources: Whether the Ubuntu sources file exists.
        """
        with tempfile.TemporaryDirectory() as folder:
            fake_sudo = os.path.join(folder, "sudo")
            with open(fake_sudo, "w", encoding="utf-8") as sudo_file:
                sudo_file.write(FAKE_SUDO)
            os.chmod(fake_sudo, stat.S_IRWXU)
            sources = os.path.join(folder, "ubuntu.sources")
            if has_sources:
                open(sources, "w", encoding="utf-8").close()
            sudo_log = os.path.join(folder, "sudo.log")
            open(sudo_log, "w", encoding="utf-8").close()
            environment = {
                "PATH": folder + os.pathsep + os.environ["PATH"],
                "SUDO_LOG": sudo_log,
                "UBUNTU_SOURCES": sources,
                "FAIL_COMMAND": fail_command,
            }

            result = subprocess.run(
                ["bash", SCRIPT, *arguments],
                env=environment,
                capture_output=True,
                text=True,
            )

            with open(sudo_log, encoding="utf-8") as log:
                commands = log.read().replace(sources, "SOURCES")
        return result.returncode, commands.splitlines()

    def test_update_reads_ubuntu_sources_with_retries(self):
        """The update reads one sources file and retries a failed download.

        A plain update reads every source on the runner, so a source the
        job never uses can fail the job before any test runs.
        """
        code, commands = self.run_script(["zsh"])

        self.assertEqual(code, 0)
        self.assertEqual(
            commands[0],
            "apt-get update -o Acquire::Retries=3"
            " -o Dir::Etc::sourcelist=SOURCES"
            " -o Dir::Etc::sourceparts=-",
        )

    def test_install_keeps_options_and_retries(self):
        """The install gets the caller's options, its packages and retries.

        A job passes an option such as --no-install-recommends to keep
        its image small, and a dropped package fails a later step.
        """
        code, commands = self.run_script(["--no-install-recommends", "zsh"])

        self.assertEqual(code, 0)
        self.assertEqual(
            commands[1],
            "apt-get install --yes -o Acquire::Retries=3"
            " --no-install-recommends zsh",
        )

    def test_failed_update_fails_before_install(self):
        """A failed update fails the script, and nothing installs.

        Otherwise the job would install from old package lists and report
        the failure later, as a missing package.
        """
        code, commands = self.run_script(["zsh"], fail_command="update")

        self.assertEqual(code, 100)
        self.assertEqual(len(commands), 1)
        self.assertTrue(commands[0].startswith("apt-get update "))

    def test_missing_sources_file_fails_the_script(self):
        """The script fails when the Ubuntu sources file is missing.

        Otherwise the update would read no source at all and still pass,
        on an image that keeps the file somewhere else.
        """
        code, commands = self.run_script(["zsh"], has_sources=False)

        self.assertEqual(code, 1)
        self.assertEqual(commands, [])


if __name__ == "__main__":
    unittest.main()
