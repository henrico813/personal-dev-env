# Try scripts

A try script lets the user try a pull request's change by hand. Read
this file when a pull request has a try script.

## Write the script

The worker writes it as `~/test-pr-<n>.sh`, where `<n>` is the pull
request's number. The script's last line is `ok` when it passes.
The script prints a `You should see: ...` line before `ok`.
It shows the before and after where it can. It never suggests a
command that competes with the hub's own commands, such as `hub next`.
A second `hub next` prints news that the hub's own `hub next` then
never prints.

The script installs the branch's build into the real install, never a
sandboxed copy, since the user's rule is that a try uses the real
install. Before it installs, it backs up what the install replaces,
so the user gets back the build they had, which may not be the
default branch's. It stops when the backup fails, such as with
`set -e`. Right after the backup, it prints a one-line command that
restores it, as `Restore: <command>`. Only then does it install.

## Run it before the user sees it

Outside an auto run, the worker runs the script before it reports
the pull request finished. It holds one lock while it runs the script
and its restore, so two try script runs never overlap. Other installs,
such as `pde-installer install`, do not take the lock.

```sh
rm -f ~/test-pr-<n>.log
mkdir -p ~/.local/state
flock -o -w 600 ~/.local/state/test-pr.lock bash -c '
  log=~/test-pr-<n>.log
  timeout -k 10 300 bash ~/test-pr-<n>.sh > "$log" 2>&1
  echo "exit $?" >> "$log"
  r=$(sed -n "/^Restore: /{s///p;q}" "$log")
  [ -z "$r" ] && exit
  bash -c "$r" >> "$log" 2>&1
  echo "restore $?" >> "$log"'
```

The command makes the lock's folder first, so flock can open the lock
file. With `-o`, a process the script leaves running does not hold the
lock. When flock gives up after 10 minutes, it exits 1 with no log.
Report a blocker to the hub, since the scripts ahead held it that long.

The script gets 5 minutes. Then `timeout` stops it, and the log shows
`exit 124`, or `exit 137` if it had to kill it. The restore still runs,
and the result is a failed one. Only the first `Restore:` line runs,
with `bash`. Its exit code goes into the log as `restore <code>`.

When the log's last line is not `restore 0`, report a blocker with the
log's path. Do not run the script again, since the real install may
still hold the branch's build. A cut-off shell call skips the restore,
so give it a timeout over 16 minutes or run it in the background.

The run is the pull request's try. Write its result into the checks
list in Testing as its try line, as `git-messages` item 5 and
`pull-request` Guardrail 4 say.

The worker's report gives the script's `You should see:` line and its
result. The result is `ok` when the script passed. When the script
exits nonzero or never prints `ok`, the result is its exit code and
its last line.

A failed result goes to the worker's normal review and fix steps,
like any failed check.

In an auto run, the worker does not run the script. The Ship step of
auto-run's [pr-loop.md](../../auto-run/references/pr-loop.md) forbids
changes to the real install during a run, since another worker's
install can replace it. The worker's result is then
`not run: an auto run may not change the real install`.

## Check the report and list it

When your handoff or message gives a worker a pull request, tell it
to follow `~/.agents/skills/herdr-hub/references/try-scripts.md` for
its try script. Workers do not load herdr-hub, so they need the path.

When a worker's report names a try script but lacks its
`You should see:` line and result, send the pull request back to its
worker. Ask it to run the script and report both lines, as Merges
does for a check that did not run.

Accept a `not run` result only when its reason shows the script
cannot apply, as Merges says for other checks. The auto run reason
above is one. Send any other `not run` result back to the worker.

Send a failed result back to the worker to fix through its normal
review and fix steps. List the pull request once its try passes, as
Merges and the lesson on a pull request whose main new part is
untested say.

Put both lines in the pull request's entry in `reviews.md`, with the
command `bash ~/test-pr-<n>.sh`, marked optional. Nothing on the pull
request, such as a fix round or its `reviews.md` entry, waits for the
user to run the script.
