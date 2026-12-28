"""Check that the backup folder got a new file in the last day.

The script runs the check using the following steps:

1. Find problems in the backup folder.
2. Report findings to the report URL.
3. Record the last run for the watchdog.

With --watchdog the script reports a missed check instead.
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path

BACKUP_FOLDER = Path("/var/backups")
MAX_AGE_SECONDS = 24 * 3600


def main(argv=None):
    """Run the steps in the module docstring and return the exit code."""
    argv = sys.argv[1:] if argv is None else argv
    last_run_file = Path(os.environ["BACKUP_CHECK_LAST_RUN"])
    report_url = os.environ["BACKUP_CHECK_REPORT_URL"]
    if "--watchdog" in argv:
        return report_missed_check(last_run_file, report_url)

    findings = find_backup_folder_problems(BACKUP_FOLDER, time.time())
    report_findings(findings, report_url)
    record_last_run(last_run_file, findings)
    return 1 if findings else 0


def find_backup_folder_problems(folder, now):
    """Step 1. Return a finding when no file is newer than a day."""
    newest = max((p.stat().st_mtime for p in folder.glob("*")), default=0)
    if now - newest > MAX_AGE_SECONDS:
        return [f"no new backup in {folder} for a day"]
    return []


def report_findings(findings, report_url):
    """Step 2. Send the findings, and send nothing when there are none."""
    if findings:
        _send_report("\n".join(findings), report_url)


def record_last_run(last_run_file, findings):
    """Step 3. Save when the run finished, for the watchdog to read."""
    record = {"finished": time.time(), "findings": findings}
    last_run_file.write_text(json.dumps(record))


def report_missed_check(last_run_file, report_url):
    """Report when the last run is missing or older than 36 hours."""
    try:
        finished = json.loads(last_run_file.read_text())["finished"]
    except (OSError, ValueError, KeyError):
        finished = 0
    if time.time() - finished < 36 * 3600:
        return 0
    _send_report("the backup check did not run", report_url)
    return 1


def _send_report(message, report_url):
    """Post one message with curl, raising when curl fails."""
    subprocess.run(
        ["curl", "--fail", "--silent", "--data-binary", message, report_url],
        check=True,
    )


if __name__ == "__main__":
    raise SystemExit(main())
