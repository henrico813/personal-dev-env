# Sessions: start, track, park and close agent sessions

The sessions capability starts each
[worker](../reference/dictionary.md#sessions) and each next hub, works
out what state every session is in, and closes or parks the ones whose
work is over. This page explains how its parts work together and where
its code is. For what each command prints, read
[hub full help](../reference/full-help.md).

## What it does

It starts workers. `hub start` takes a todo card, writes the worker's
handoff file and starts the worker. `hub launch` starts a worker from a
handoff file someone already wrote. A worker also runs `hub launch
--successor` to start its own next session.

It passes a hub's work on. `hub handoff` starts the next hub and
records the handoff. `hub adopt` makes this hub take over an older hub
that no handoff named, or records a worker this hub did not launch.
After either one takes over a hub, a session review looks at the old
hub when `hub` can read its session.

It tracks sessions. `hub status` prints one row per session with its
[lifecycle state](../reference/dictionary.md#lifecycle), such as
working, kept or to-park. `hub alive` tells whether one session still
works, from the data of the session's own agent program, so it also
sees sessions that Herdr does not list.

It closes sessions. `hub clean` runs the tidy pass, which closes each
to-close session and parks each to-park one. `hub park` parks one
session now, and `hub stop` closes one worker's tab now.

## How the parts work together

Every command starts the same way. `hub/src/main.rs` reads the command
line and builds an `Invocation`, and `run` in `hub/src/commands/mod.rs`
calls the command's file. The command file reads its flags and calls
the work in the capability folder.

Take `hub park NAME`. `commands/sessions/park.rs` calls `run_park` in
`sessions/closing.rs`. That gathers the session's facts with
`sessions/facts.rs`, which asks Herdr, `card` and the agent programs as
few times as it can. `decide_lifecycle` in `sessions/lifecycle.rs` then
applies the ten lifecycle rules in order, and the first rule that
matches gives the state. It reads only the facts and calls nothing
outside the program.

Only a session whose state is to-park is parked. `park_session` in
`sessions/parking.rs` works the state out again, saves the parked
record, links the session to its card, checks the state once more and
then closes the tab. Just before the tab closes,
`sessions/tab_still_free.rs` checks that closing it loses nothing. The
order means a crash at any step leaves a session the next tidy pass
can handle.

`hub clean` goes the same way for many sessions at once.
`sessions/tidy.rs` plans which tabs may close, and uses the same
parking steps for each to-park session. A session in the user's desk
is never closed or parked, and neither is one that finished less than
ten minutes ago (`FINISH_WAIT` in `sessions/lifecycle.rs`). While
`hub status` shows a problem line, the tidy pass changes nothing.

`hub status` uses the same facts and rules and only prints them,
through `sessions/status_table.rs`. The [board](board.md) reads
sessions through the same steps.

## Where it lives in the code

The capability folder is `hub/src/sessions/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub start` | `hub/src/commands/sessions/start.rs` | `sessions/starting.rs` |
| `hub launch` | `hub/src/commands/sessions/launch.rs` | `sessions/launching.rs` |
| `hub handoff` | `hub/src/commands/sessions/handoff.rs` | `sessions/handing_off.rs` |
| `hub adopt` | `hub/src/commands/sessions/adopt.rs` | `sessions/handing_off.rs` |
| `hub status` | `hub/src/commands/sessions/status.rs` | `sessions/status_table.rs` |
| `hub alive` | `hub/src/commands/sessions/alive.rs` | `sessions/liveness.rs` |
| `hub clean` | `hub/src/commands/sessions/clean.rs` | `sessions/closing.rs` |
| `hub park` | `hub/src/commands/sessions/park.rs` | `sessions/closing.rs` |
| `hub stop` | `hub/src/commands/sessions/stop.rs` | `sessions/closing.rs` |

`sessions/starting_values.rs` opens the new Herdr tab for every kind
of start, and `sessions/session_review.rs` writes and starts a session
review. The tests are in `hub/tests/hub/commands/sessions/` and
`hub/tests/hub/sessions/`.

## What it saves

- A parked record for each parked session, one JSON file in
  `hub/parked/` in the state folder. Every hub on the machine shares
  the folder. `hub/src/shared/parked_records.rs` reads and writes it.
- Lines in the run folder's event log, such as `worker_added`,
  `handoff` and `parked`. The [watch](watch.md) reads `worker_added`
  to learn which workers to watch.
- One line in `notes.md` for each start, each park and each session
  the tidy pass closes.
- The handoff file `hub start` writes, under `handoffs/` in the state
  folder.

## Related pages

- [hub dictionary](../reference/dictionary.md), for session, worker,
  handoff and each lifecycle word.
- [Starting a card with hub start](start-a-card.md), for why
  `hub start` writes the handoff itself.
- [Starting a card from the phone](start-from-the-phone.md), for the
  board key that runs `hub start`.
- [What changed from the Python hub](python-hub.md), in its sections
  [Closing and parking](python-hub.md#closing-and-parking),
  [Hubs and handoffs](python-hub.md#hubs-and-handoffs) and
  [hub status](python-hub.md#hub-status).
- [Board](board.md), which shows every session and can start the tidy
  pass.
- [Layout](layout.md), which keeps the desk and the sidebar.
- [hub full help](../reference/full-help.md), for each command's output.
