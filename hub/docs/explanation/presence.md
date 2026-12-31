# Presence: save whether the user is away

The presence capability saves one fact, whether the user is
[away](../reference/dictionary.md#presence) or back. Every hub on the
PC reads the same fact, and several other capabilities act on it. This
page explains what the fact changes and where its code is. For what
each command prints, read [hub full help](../reference/full-help.md).

## What it does

It marks the user away. `hub away` saves the time the user left and
prints it, such as `Away since 17:51.` When the user was away already,
it keeps the saved time. It then lists each open question that can go
on as a pick, so the hub can make each one that need not wait a pick
with `hub picks add`.

It marks the user back. `hub back` saves that the user is here and
prints what `hub picks` prints, so the user reads what went ahead
without them.

Both commands also show the state on the sidebar. The word `away`
sits on the row of the first front hub, the one the sidebar's "go to"
list shows first. A hub runs either command only on the user's word.

## How the parts work together

`commands/presence/away.rs` calls `run_away` in `presence/mod.rs`, and
`commands/presence/back.rs` calls `run_back` there. Those two
functions are the only code that writes the away state. They write it
through `presence/away_file.rs`, which keeps it in `away.json`.
`run_away` reads the open questions through `decisions/questions.rs`
for its list of questions that can go on as picks.

Every other part of the hub only reads the file, through `read_away`
or `is_user_away`, which wraps it. These are the readers.

- [Decisions](decisions.md). `hub waiting` puts the word `away` beside
  the wait count on the front hub's sidebar row. `hub ask` and
  `hub picks` read the state too. While the user is away, `hub ask`
  files a question as a pick when its `Recommended:` line names one
  choice, unless the asker passes `--wait`.
- [Watch](watch.md). `hub watch` sends the phone one notice that names
  the new waits, only while the user is away.
- [Sessions](sessions.md). The hub line of `hub status` says whether
  the user is here or away, and `hub handoff` reads the state too.
- [Layout](layout.md). The sidebar code writes the word `away` on the
  front hub's row.
- [Board](board.md). `hub board --json` gives the state to regent's
  board strip on the phone.

An auto run does not read the file itself. The auto hub learns the
state from the first line of `hub status`.

The board's SINCE YOU LEFT block is not part of presence. It lists
what happened since the user's last key or tap on the board, and it
keeps that time in its own file.

## Where it lives in the code

The capability folder is `hub/src/presence/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub away` | `hub/src/commands/presence/away.rs` | `presence/mod.rs` |
| `hub back` | `hub/src/commands/presence/back.rs` | `presence/mod.rs` |

`presence/away_file.rs` reads and writes the file for both. The tests
are in `hub/tests/hub/commands/presence/`.

## What it saves

- `away.json` in the state folder, one file per PC. It holds the one
  away state for every run folder. `hub away` and `hub back` write it,
  and the readers above read it. When the file cannot be read,
  `hub status` prints a problem line about it.

## Related pages

- [hub dictionary](../reference/dictionary.md#presence), for away and
  back.
- [Away mode](away-mode.md), for what away mode gives the user and
  which questions still wait.
- [Decisions](decisions.md), for the wait list and the picks.
- [Watch](watch.md), for the notices the phone gets.
- [Sessions](sessions.md), for `hub status`.
- [hub full help](../reference/full-help.md), for each command's output.
