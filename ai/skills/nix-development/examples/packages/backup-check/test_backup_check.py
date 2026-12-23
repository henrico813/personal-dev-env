"""Tests for the backup check example."""

import os
import time

import pytest

import backup_check

TWO_DAYS_SECONDS = 2 * 24 * 3600


@pytest.fixture
def sent(monkeypatch):
    """The messages the script tried to post, in place of curl."""
    messages = []
    monkeypatch.setattr(
        backup_check,
        "_send_report",
        lambda message, url: messages.append(message),
    )
    return messages


class TestFindBackupFolderProblems:
    """Step 1, which decides whether the backup folder is stale."""

    def test_reports_folder_without_new_file(self, tmp_path):
        """A folder with no file from the last day must give a finding.

        A backup that stopped is the failure this check exists to report.
        """
        old_file = tmp_path / "backup.tar"
        old_file.write_text("data")
        two_days_later = old_file.stat().st_mtime + TWO_DAYS_SECONDS

        findings = backup_check.find_backup_folder_problems(
            tmp_path, two_days_later
        )

        assert findings == [f"no new backup in {tmp_path} for a day"]

    def test_ignores_old_files_beside_new_one(self, tmp_path):
        """A folder whose newest file is new must give no finding.

        A backup folder keeps old archives beside the newest one. A check
        that judged it by an old file would report every day, and a check
        that always reports gets ignored.
        """
        old_file = tmp_path / "old.tar"
        old_file.write_text("data")
        new_file = tmp_path / "new.tar"
        new_file.write_text("data")
        now = new_file.stat().st_mtime
        two_days_ago = now - TWO_DAYS_SECONDS
        os.utime(old_file, (two_days_ago, two_days_ago))

        findings = backup_check.find_backup_folder_problems(tmp_path, now)

        assert findings == []


class TestReportMissedCheck:
    """The watchdog, which reports when the nightly check stopped."""

    def test_reports_stale_run(self, tmp_path, sent):
        """A last run from two days ago must send one report and fail.

        The watchdog is the only alert when the nightly timer stops.
        """
        last_run_file = tmp_path / "last-run.json"
        two_days_ago = time.time() - TWO_DAYS_SECONDS
        last_run_file.write_text(f'{{"finished": {two_days_ago}}}')

        exit_code = backup_check.report_missed_check(last_run_file, "url")

        assert exit_code == 1
        assert sent == ["the backup check did not run"]

    def test_accepts_recorded_run(self, tmp_path, sent):
        """A run that record_last_run just saved must send nothing.

        The check and the watchdog must agree on the last-run file's
        format, or the watchdog sends a false alarm every day.
        """
        last_run_file = tmp_path / "last-run.json"
        backup_check.record_last_run(last_run_file, [])

        exit_code = backup_check.report_missed_check(last_run_file, "url")

        assert exit_code == 0
        assert sent == []
