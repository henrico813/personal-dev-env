# History: read what the user and sessions did before now

The history capability reads what already happened in agent sessions
and to cards: what the user typed, a session's
[transcript](../reference/dictionary.md#history), each model step, a
week's message counts and a card's
[timeline](../reference/dictionary.md#history). It writes no file.
This page explains where each command reads from and where its code
is. For what each command prints, read
[hub full help](../reference/full-help.md).

## What it does

It finds what the user typed. `hub typed` prints what the user typed
in every top-level session on the machine since a given time. A hub
runs it before it lists a question as waiting, since the user may have
answered in another hub's chat.

It prints a transcript. `hub transcript` prints one session's messages
as JSON. `hub transcript --card KEY` prints one such line for each
session the card's note lists.

It prints a card's timeline. `hub timeline` prints one card's state,
then its Log lines and the hub's events about it from the last 7 days,
oldest first. The board's card details page shows the same Log and
event lines, without the state line.

It lists model steps. `hub usage` prints each model step of one local
day, with its tokens, as JSON.

It counts a week. `hub week` counts the user's own messages last week,
Monday to Sunday in local time, so the user can see whether a change
lets them reply less often. `hub week --send` also sends those lines
to the phone as a notice.

## How the parts work together

None of the five commands keeps a store of its own. The four that
read sessions read the data that an agent program, such as OpenCode
or Pi, already keeps about its sessions. The code that knows each
program's data is not in this capability; it is in
`hub/src/external/programs/`, one module per program. Such a command
asks every program `hub` reads, so its output covers a session
whichever program ran it.

`hub timeline` reads no transcript. It reads the card's note through
`card`, and the [event log](../reference/dictionary.md#the-run-folder)
of each run folder whose events changed in the last 7 days. It keeps
an event that names the card or one of its sessions. One board read
gives the state line, and that read asks Herdr and the agent programs,
as the board does.

`hub week` reads one more file, `~/.config/hub/week-baselines`. It
holds the user's own numbers to compare each week with, and the lines
show no baselines when the file does not exist.

The one hard part is telling the user's words from the hub's. Hubs and
the watch type into sessions too, and the agent program stores their
text as if the user wrote it. `is_typed_by_user` in
`history/typed_text.rs` tells the two apart, and every caller that
counts or prints the user's text goes through it. `hub typed` and
`hub week` both depend on it. The [messages](messages.md) capability
helps here: each message the hub delivers starts with `hub: `.

Follow `hub typed`. `commands/history/typed.rs` reads the time from
its flags and calls `history/typed_since.rs`. That asks each program
for the text typed since the time, drops what a hub or the watch
typed, and prints the rest.

`hub transcript` and `hub usage` print JSON because scripts read them.
The session-review skill's scripts read both, through
`session_source.py` in `ai/skills/session-review/scripts/`.
`session_stats.py` there reads one session with it, and
`day_usage.py` a day's usage.

## Where it lives in the code

The capability folder is `hub/src/history/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub typed` | `hub/src/commands/history/typed.rs` | `history/typed_since.rs` |
| `hub transcript` | `hub/src/commands/history/transcript.rs` | `history/session_messages.rs` |
| `hub usage` | `hub/src/commands/history/usage.rs` | `history/model_steps.rs` |
| `hub week` | `hub/src/commands/history/week.rs` | `history/week_counts.rs` |
| `hub timeline` | `hub/src/commands/history/timeline.rs` | `history/card_history.rs` |

`history/typed_text.rs` holds the check that `hub typed` and
`hub week` share. The tests are in `hub/tests/hub/commands/history/`
and `hub/tests/hub/history/`.

## Related pages

- [hub dictionary](../reference/dictionary.md#history), for
  transcript, model step and timeline.
- [Sessions](sessions.md), whose `hub alive` reads the same program
  data to tell whether a session still works.
- [hub full help](../reference/full-help.md), for each command's output.
