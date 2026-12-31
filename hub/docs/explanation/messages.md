# Messages: send text to sessions and read what they report

The messages capability carries text between the hub and its workers.
A [message](../reference/dictionary.md#the-run-folder) goes from the
hub to a session, and a report or a note comes back into the run
folder. This page explains how its parts work together and where its
code is. For what each command prints, read
[hub full help](../reference/full-help.md).

## What it does

It sends a message to a session. `hub send` sends the text now when
the session can take it, and holds it otherwise. `hub at` stores a
message to send at a time today, to named sessions or to every live
worker.

It lets a worker take its own messages. `hub inbox` prints the
messages held for a session and counts each as delivered.

It brings a worker's result back. A worker runs `hub report` to write
its report into the run folder. The hub runs `hub read` to print the
report and file it as read.

It keeps the hub's log. `hub note` adds one timed line to `notes.md`.

A message is in one of a few states. A held message waits until its
session can take it. An unsure message may have arrived. A not sent
message did not arrive.

## How the parts work together

Follow one message. `commands/messages/send.rs` calls `run_send` in
`messages/delivery.rs`. It writes the message as one file in the run
folder's `sends/` before it calls Herdr, so a crash leaves the text on
disk. The file's name ends in the message's state, such as
`docs-fix.20261110-221502.1.held`.

`choose_delivery` in `messages/queue.rs` then decides what happens. It
holds every rule about when a message goes. Some agent programs take a
message while they work, and others only when idle. A session that is
blocked, or whose pane the user is in, waits for its message. So does
a message behind an older one. A parked session is reopened and gets
the message once it starts. A session that handed its card to a
successor has the message sent to the successor.

A held message goes out later. `hub next`, in the
[watch](watch.md) capability, calls the same queue code on each check
and sends every held message whose session can now take it, oldest
first. `messages/timed.rs` moves each stored `hub at` message into
that queue when its time comes.

Now follow one report. `commands/messages/report.rs` calls
`run_report` in `messages/reports.rs`. It names the report after the
session that runs the command, so a worker cannot report under another
name. It checks the report's header before it writes anything, writes
the file whole, and records the report in the event log with the git
facts of the worker's worktree. `hub next` sees the new report and
prints a line for the hub, and `hub read` prints the report and
renames it.

## Where it lives in the code

The capability folder is `hub/src/messages/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub send` | `hub/src/commands/messages/send.rs` | `messages/delivery.rs` |
| `hub inbox` | `hub/src/commands/messages/inbox.rs` | `messages/delivery.rs` |
| `hub at` | `hub/src/commands/messages/at.rs` | `messages/timed.rs` |
| `hub report` | `hub/src/commands/messages/report.rs` | `messages/reports.rs` |
| `hub read` | `hub/src/commands/messages/read.rs` | `messages/reports.rs` |
| `hub note` | `hub/src/commands/messages/note.rs` | `messages/reports.rs` |

`messages/queue.rs` holds the message rules that `hub send` and
`hub next` share. The tests are in `hub/tests/hub/commands/messages/`.

## What it saves

Everything is in the run folder.

- `sends/`, one file per message that waits or may not have arrived.
  `hub send` writes it, and `hub next` and `hub inbox` deliver it.
- `timed/`, one file per `hub at` message until its time. Deleting the
  file before that time cancels the message.
- `report-NAME.md`, a worker's unread report, which `hub read` renames
  to `report-NAME.HHMM.read`.
- `notes.md`, the hub's log. `hub note` adds to it, and so does
  `hub read --note`.
- Lines in the event log for each report and each read, and for each
  change to a message, such as `held`, `delivered` and `not_sent`.

## Related pages

- [hub dictionary](../reference/dictionary.md#the-run-folder), for
  message, held, unsure, not sent and report.
- [Report results](report-results.md), for what a report's header is
  for and why `hub` records git facts with it.
- [What changed from the Python hub](python-hub.md), in its sections
  [Reports and notes](python-hub.md#reports-and-notes) and
  [Messages](python-hub.md#messages).
- [Watch](watch.md), which delivers held messages and tells the hub of
  each new report.
- [hub full help](../reference/full-help.md), for each command's output.
