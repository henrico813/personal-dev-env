"""Tests for the job in ci.yml that sums up the other jobs."""

import os
import re
import unittest

WORKFLOW = os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "..",
    "..",
    ".github",
    "workflows",
    "ci.yml",
)

# A job's name sits two spaces in, and an entry of its needs list six.
JOB_NAME = re.compile(r"^  ([A-Za-z0-9_-]+):$")
JOB_LEVEL_LINE = re.compile(r"^  [^ #]")
NEEDS_ENTRY = re.compile(r"^      - ([A-Za-z0-9_-]+)$")


def read_job_lines():
    """Return each job's name with the lines of its block.

    The runner's Python has no YAML parser to rely on, so this reads the
    file's layout instead.

    Raises:
        ValueError: When a line at the depth of a job's name is not a
            plain name, since skipping it would hide that job.
    """
    with open(WORKFLOW, encoding="utf-8") as workflow:
        lines = workflow.read().splitlines()
    jobs = {}
    block = None
    for line in lines[lines.index("jobs:") + 1 :]:
        name = JOB_NAME.match(line)
        if name:
            block = jobs.setdefault(name.group(1), [])
        elif JOB_LEVEL_LINE.match(line):
            raise ValueError(f"cannot read a job's name from {line!r}")
        elif block is not None:
            block.append(line)
    return jobs


def read_needed_jobs(job_lines):
    """Return the names in the needs list of a job with these lines."""
    first_entry = job_lines.index("    needs:") + 1
    needed = []
    for line in job_lines[first_entry:]:
        entry = NEEDS_ENTRY.match(line)
        if not entry:
            break
        needed.append(entry.group(1))
    return needed


class TestCiOkJob(unittest.TestCase):
    """The ci-ok job, the one check that branch protection names."""

    def test_ci_ok_needs_every_other_job(self):
        """The needs list of ci-ok names every other job in ci.yml.

        A job left out of the list can fail and ci-ok still passes, so
        its failure would not block a merge.
        """
        jobs = read_job_lines()

        self.assertIn("ci-ok", jobs)
        other_jobs = sorted(name for name in jobs if name != "ci-ok")
        self.assertEqual(
            sorted(read_needed_jobs(jobs["ci-ok"])),
            other_jobs,
            "add each new job to the needs list of ci-ok",
        )

    def test_ci_ok_runs_after_failed_job(self):
        """The ci-ok job runs even when a job it needs has failed.

        Without `if: always()` GitHub skips ci-ok after a failed job, and
        it counts a skipped required check as passed.
        """
        jobs = read_job_lines()

        self.assertIn("    if: always()", jobs["ci-ok"])


if __name__ == "__main__":
    unittest.main()
