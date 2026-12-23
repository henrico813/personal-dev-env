# CI scripts

Read this before you write or review a script that a CI job runs.
Each section gives rules of "Scripts that CI runs" in
[SKILL.md](../SKILL.md), with their reason and an example.
[Sources](sources.md) quotes the guide each rule comes from.

## Contents

- Which language
- Start commands as argument lists, with a time limit
- Refuse an empty run
- Keep the output and the times
- Test the script
- Say where, never what

## Which language

- A Python script takes the shape that "11. Scripts" of
  `python-development` gives.
- Keep a shell script to a small wrapper: a few commands in a row.
  Rewrite it in a tested language when it passes 100 lines, or when
  it needs more than simple control flow, such as its own argument
  parsing or a loop with state.
- Run `shellcheck` on each shell script you add or change. It finds
  unquoted values and other mistakes that `bash -n` does not.
- Write error messages to stderr: `echo "no report found" >&2`.

## Start commands as argument lists, with a time limit

A command built as one string is read by a shell, which splits and
expands it again. A branch or file name with a space, a quote or a
`$` then changes what runs. An argument list reaches the program as
written.

```sh
# Bad: a second shell reads the branch name as code.
sh -c "git log $BASE..$BRANCH"

# Good: the name stays one argument.
git log "$BASE..$BRANCH"
```

This is a fragment of a Python script, not a whole one. It starts
one check with no shell and a time limit:

```python
TIMED_OUT = 124


def run_check(name, argv, log_dir, limit_seconds):
    """Run one check and keep its whole output in a log file.

    Args:
        name: The check's name, used for the log file's name.
        argv: The command as a list, such as ["make", "check"].
        log_dir: The folder that gets one log file per check.
        limit_seconds: The longest the command may run.

    Returns:
        The command's exit code, or TIMED_OUT when it ran too long.
    """
    with (log_dir / f"{name}.log").open("w") as log:
        try:
            done = subprocess.run(
                argv,
                stdout=log,
                stderr=subprocess.STDOUT,
                timeout=limit_seconds,
                check=False,
            )
        except subprocess.TimeoutExpired:
            return TIMED_OUT
    return done.returncode
```

- Never pass `shell=True`, and never join arguments into one string.
- A command with no time limit can hang until the job's own limit
  ends it, and the log then says nothing about which command hung.
- Set each limit a little above the command's slowest good run. Read
  that time from the summary files of recent runs.
- A command that timed out did not pass, so it gets a nonzero code.

## Refuse an empty run

A runner that finds no tests has checked nothing. Make it stop with
an error:

```python
def find_test_files(folder):
    """Find the test files, and stop when the folder has none.

    Args:
        folder: The folder to search.

    Returns:
        The test files, sorted by name.

    Raises:
        SystemExit: When no file matches, since an empty run would
            exit 0 and read as a pass.
    """
    files = sorted(folder.glob("test_*.py"))
    if not files:
        sys.exit(f"no test files in {folder}; refusing an empty run")
    return files
```

Find the tests by a pattern, as above. A list of names typed into
the script or the workflow file drops each new file.

## Keep the output and the times

- Write each check's whole output to its own log file. Print only
  the last lines of a failed check, such as 30, with the log's path.
  A reader then sees the error first and can still open the rest.
- Write one summary file per run, such as `summary.json`, with each
  check's exit code and seconds. The slow check is then a number in
  a file, not a guess.
- Compare the summary with the time target for a full run in the
  repository's docs when you add a check. When the docs state no
  target, propose one in your report, and leave the docs to the
  user. Ten minutes is a common target.
- Read the result from the script's final exit code. Exit 1 when any
  check's code is not 0, so one failed check fails the run. Never
  take the highest code: in Python, a command that a signal killed
  has a negative code, and the highest of 0 and -9 is 0.

## Test the script

A CI script decides what merges, so a mistake in it passes broken
code. Give it tests in the repository. Run them in a CI job that the
script's own job `needs`, so a broken script stops before it judges
any code. Test that:

- a failed check, a failed build and an empty run each reach the
  exit code;
- a command that passes its time limit counts as failed;
- the script finds a file added after the test was written.

`behavior-focused-testing` says what to test, and the language
skill, such as `python-development`, says how to write the tests.

## Say where, never what

A script that searches for secrets or private names prints the file
and line of each match, never the matched text. CI logs of a public
repository are public.

```sh
# Bad: prints each matched line into the log.
grep -n "$PATTERN" "$file"

# Good: prints only the file and the line number.
PATTERN="$PATTERN" awk '
    $0 ~ ENVIRON["PATTERN"] { print FILENAME ":" FNR; found = 1 }
    END { exit !found }
' "$file"
```

Like `grep`, the `awk` line exits 0 when it found a match and 1 when
it found none, so the script can tell the two apart. A pipe through
`cut` or `sed` would hide that code.
