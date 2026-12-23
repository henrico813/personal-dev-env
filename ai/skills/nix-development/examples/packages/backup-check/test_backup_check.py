"""Tests for the backup check example."""

import backup_check


def test_find_backup_folder_problems_reports_old_folder(tmp_path):
    """A folder with no file from the last day must give a finding.

    A backup that stopped is the failure this check exists to report.
    """
    old_file = tmp_path / "backup.tar"
    old_file.write_text("data")
    two_days_later = old_file.stat().st_mtime + 2 * 24 * 3600

    findings = backup_check.find_backup_folder_problems(
        tmp_path, two_days_later
    )

    assert findings == [f"no new backup in {tmp_path} for a day"]
