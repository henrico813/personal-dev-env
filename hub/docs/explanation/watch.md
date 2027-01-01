# Watch: notice what needs the hub or the user

The watch capability notices what needs the hub or the user and wakes
them. It has two programs. [`hub next`](../reference/dictionary.md#watch)
is the hub's own watcher, and `hub watch` is one program per machine
that runs outside every chat. This page explains how the two work
together and where their code is. For what each command prints, read
[hub full help](../reference/full-help.md).

## What it does

It tells the hub what happened. `hub next` waits until something needs
the hub, prints one line about it, and ends. Its end starts the hub's
next turn. Each fact it prints a line about is news, such as a new
report or a blocked worker.

It keeps workers moving. `hub watch` prods a worker that sits idle
with no report since the hub started it or last sent it a message,
and a worker whose wait ended. A prod
is a line the watch has Herdr type into the worker's pane. The watch
never types into a hub's pane.

It lets a worker wait on a long job. A worker runs `hub wait` before
it ends its turn, and the watch prods it once the job ends or the
deadline passes.

It asks for handoffs. The watch sends a handoff ask to each idle
session past 150K tokens of context, with or without a hub.

It runs scheduled jobs. Once a minute the watch starts each job of the
job file that is due.

It wakes hubs on changes. Once a minute the watch starts a scan,
`hub watch wake`, which reads the board. It tells the hub that owns a
failed check, a finished request or a needed rebase once, and every
hub of a freed worker slot. Each such change is a wakeup, and the
hub's `hub next` prints it.

It shows faults. Once a minute the watch writes `faults.json`, which
the board and `hub waiting` show: a hub that stopped reading its
reports, the tabs of ended runs, and a wakeup whose card's hub ended.

It reaches the phone. The watch sends one notice that names the waits
that came in while the user is away. It also sends one for a failed or
skipped update, and one for an auto run that stalls.

## How the parts work together

Follow one `hub next`. `commands/watch/next.rs` calls `run_next` in
`watch/news.rs`. On each check it sends the held messages whose
session can now take them, through the
[messages](messages.md) capability, and looks for news.
`choose_news` picks the most urgent news in a fixed order. A message
that was not sent or is unsure comes first, since nothing prints it
again. Other news follows, such as reports, blocked workers and
unanswered prods.

The minute pass is the slow part of `hub next`, at most once a minute.
It reads the card counts and finds finished sessions and the cards a
merge left open. It never closes or parks a session; only the
[sessions](sessions.md) commands do.

Now follow `hub watch`. `hub watch start` names this hub as the run's
hub and starts the watch when none runs on the machine.
`run_watch` in `watch/mod.rs` then checks every few seconds, in
`check_once`. It reads each run folder whose event log names a hub. A
worker is watched once `hub start`, `hub launch` or `hub adopt` added
it to the run. The watch keeps what it did as its own lines in the
run's event log, through `watch/events.rs`, so a restarted watch does
not prod twice.

A report that waits ten minutes (`MISSED_AFTER` in `watch/mod.rs`)
with no `hub next` line goes back to
the hub as a line its next `hub next` prints. It goes to the phone
only when the hub is gone.

Each minute `run_watch` also calls `save_found_faults` in
`watch/faults.rs`. It finds the faults and writes `faults.json` whole,
with the wake scan's faults from `wake-faults.json` while it is under
15 minutes old.

Now follow one scan. `hub watch wake` calls `run_watch_wake` in
`watch/wakeups.rs`. It takes `wakeups.lock`, so two scans never hand
one change twice. It asks Herdr for its sessions and reads each run's
log, to learn which run owns each session. When no run is open, it
reads no board. With every log read, it finds the no-hub faults below;
otherwise it stops. When a run is open, it reads when the `prs` list
was saved, then the board. `ScanReads` notes
whether it read every log and every card, and whether the list is
fresh.

Each kind of wakeup is a `WakeupSource` listed in `SOURCES`: finished
requests, failed checks, the freed slot and needed rebases. A source
first says whether it can trust this scan's reads. A failed check
needs every card, every log and a list saved in the last 30 minutes. A
needed rebase needs every card and every log, and comes from the
branch check that [board](board.md#how-the-parts-work-together)
explains. A source left out keeps its saved state for a later scan.
Each other source finds its wakeups and names the runs that get each.
`find_owning_run` gives the run that had the session, and
`find_reading_run` passes its lines to a run that adopted it. The scan
keeps the first wakeup of each ID that an open run takes, and records
those in `wakeups.json`. Only then does it append a `wakeup_handed`
line to each run's log, so a failed append loses a line and never
prints one twice.

A wakeup for a card that has a session and that no open run reads
now is a fault for that card, such as
`DEMO-12 PR #498 fails, no hub to fix it`. A card keeps the first, in
the order of `SOURCES`. A scan that read every log writes these whole
to `wake-faults.json`, with
`save_no_hub_faults` in `watch/faults.rs`. With no open run, the scan
reads only the cards that local sessions and saved waits name, such as
`DEMO-12` for `demo-12-impl`, into one `NoHubScan`. Each source's
`add_unowned_without_hub` adds its faults from it. That scan records
nothing in `wakeups.json`, so a hub that starts later still gets each
failed check and needed rebase.

To add a kind of wakeup, add a `Wakeup` value and its ID in
`shared/wakeups.rs`, and its line in `format_wakeup_line` and its JSON
fields in `describe_wakeup`, both in `watch/news.rs`. Then add a type
in `watch/wakeups.rs` that implements `WakeupSource`, and list it in
`SOURCES`. Override `is_kept_past_age` only when the source drops its
own entries, as failed checks and needed rebases do; the scan cuts
every other entry after 7 days. When the wakeup has a card, set
`no_hub` on what `find_wakeups` finds, and override
`add_unowned_without_hub`, so a card whose hub ended shows a fault.
Add its line to the help of `Next` in
`src/commands/cli.rs`, which `make docs` copies into
[hub full help](../reference/full-help.md#hub-next), and to the
herdr-hub skill's Wake on news section.

The watch does not decide whether an auto run stalled. It asks
`auto/stall.rs` in the [auto](auto.md) capability and sends the
answer to the phone. Each minute it also sets every worker's "needs
you" mark from the wait list, which the
[decisions](decisions.md) capability builds.

## Where it lives in the code

The capability folder is `hub/src/watch/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub next` | `hub/src/commands/watch/next.rs` | `watch/news.rs` |
| `hub watch` | `hub/src/commands/watch/watch.rs` | `watch/mod.rs`, `watch/jobs.rs`, `watch/wakeups.rs` |
| `hub wait` | `hub/src/commands/watch/wait.rs` | `watch/wake_after_job.rs` |

`hub/src/commands/watch/watch.rs` also holds the `start`, `run`, `job`
and `wake` steps of `hub watch`. `watch/handoff_asks.rs` sends the
handoff asks, `watch/notices.rs` and `watch/phone.rs` reach the phone,
and `watch/background.rs` starts the watch so it outlives the command
that started it. The tests are in `hub/tests/hub/commands/watch/` and
`hub/tests/hub/watch/`.

## What it saves

- `waits/NAME.json` in the run folder, one file per worker that waits
  on a job. `hub wait` writes it and the watch reads it.
- Lines in the run folder's event log. Most are the watch's own,
  which only the watch reads back. Its `report_missed` and
  `prod_unanswered` lines, and a scan's `wakeup_handed` lines, are for
  `hub next`, which prints them.
- The watch's lock and `handoff-asks.json`, in `hub/` in the state
  folder. The lock keeps one watch per machine. The asks file holds
  the highest context each session was asked at.
- `wait-notices.json`, also in `hub/` in the state folder, so the
  phone hears of a wait once.
- `wakeups.json` and the scan's `wake.log`, also in `hub/` in the
  state folder. The first keeps what a scan needs from the one before,
  so each wakeup reaches its hub once. The second holds the last
  scan's errors.
- The job runner's files under `hub/jobs/` in the state folder: one
  line per run, the last run's output for each job, and a lock while a
  job runs.

## Related pages

- [hub dictionary](../reference/dictionary.md#watch), for watcher,
  news, minute pass, prod, idle, handoff ask, stall, wakeup, scan and
  wakeup source.
- [The question list and wait notices](question-screen.md), for the
  notices the phone gets.
- [What changed from the Python hub](python-hub.md#hub-next), in its
  section on `hub next`.
- [Messages](messages.md), whose held messages `hub next` delivers.
- [Auto](auto.md), which finds a stalled auto run.
- [hub full help](../reference/full-help.md), for each command's output.
