# Script example

This page shows the shape that the "Scripts" section of
[SKILL.md](../SKILL.md#11-scripts) sets for a one-off, CI or sysadmin
script. The script warns when a backup folder has had no new backup
for a day.

- The docstring's three steps match the three calls in `main`, in the
  same order.
- `main` only calls the steps and passes each result on. Its last
  line turns the result of `pick_old_folders` into the exit code.
- `pick_old_folders` reads the clock itself, since reading it is part
  of that step's work.
- A step may be thin. `read_newest_times` loops over the folders, and
  the helper reads one folder.
- The step functions follow `main` in step order. The one helper,
  `_read_newest_mtime`, comes last.

```python
"""Warn about backup folders with no backup in the last day.

1. Read the time of the newest backup in each folder.
2. Pick the folders whose newest backup is over a day old.
3. Print one warning line for each of those folders.
"""

import sys
import time
from pathlib import Path

FOLDERS = (Path("/srv/backup/db"), Path("/srv/backup/files"))
MAX_AGE_SECONDS = 24 * 60 * 60


def main():
    """Run the steps above and return 1 when a backup is old."""
    newest = read_newest_times(FOLDERS)
    old = pick_old_folders(newest)
    print_warnings(old)
    return 1 if old else 0


def read_newest_times(folders):
    """Read the time of the newest backup in each folder.

    Args:
        folders: The backup folders to read.

    Returns:
        Each folder's newest backup time, or 0 when it has no file.
    """
    return {folder: _read_newest_mtime(folder) for folder in folders}


def pick_old_folders(newest):
    """Pick the folders whose newest backup is over a day old.

    Args:
        newest: Each folder's newest backup time, in seconds.

    Returns:
        The folders to warn about.
    """
    now = time.time()
    return [
        folder
        for folder, mtime in newest.items()
        if now - mtime > MAX_AGE_SECONDS
    ]


def print_warnings(folders):
    """Print one warning line for each folder.

    Args:
        folders: The folders with no backup in the last day.
    """
    for folder in folders:
        print(f"no backup in the last day: {folder}")


def _read_newest_mtime(folder):
    """Read the last modified time of the newest file in one folder.

    Args:
        folder: The folder to read.

    Returns:
        The newest file's last modified time, or 0 when it has no file.
    """
    times = [
        path.stat().st_mtime for path in folder.iterdir() if path.is_file()
    ]
    return max(times, default=0)


if __name__ == "__main__":
    sys.exit(main())
```
