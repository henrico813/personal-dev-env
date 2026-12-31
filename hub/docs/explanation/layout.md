# Layout: place sessions in Herdr and set the marks they show

The layout capability keeps Herdr's sidebar in order, keeps the user's
[desk](../reference/dictionary.md#sessions), sets and clears each
session's "needs you" mark, and moves the user's screen to a session.
This page explains how its parts work together and where its code is.
For what each command prints, read
[hub full help](../reference/full-help.md).

## What it does

It marks a session that waits on the user. `hub flag` saves a flag
wait for a session, with one line that says what the session waits
for, and marks its pane "needs you". `hub unflag` ends the wait and
clears the mark.

It keeps the desk. `hub desk` makes the `desk` workspace when it is
missing, with the board in its first tab and a shell in its second.
Its `add`, `rm` and `move` steps put a session on the desk, take it
off, or change its place there.

It orders the sidebar. `hub gather` moves the hubs' workspaces and the
desk to the top. `hub restore` sets Herdr's agent list, headed
"go to": the front hubs, then the desk's agents in tab order, then
only the sessions that wait on the user.

It moves the user's screen. `hub go` shows the next hub, or the tab of
a named session.

## How the parts work together

Follow one flag. `commands/layout/flag.rs` calls
`layout/needs_you.rs`, which saves the flag wait first. The wait is a
session wait, kept by the [decisions](decisions.md) capability, so
`hub waiting` prints it in every hub on the PC.

The mark comes second, and it follows the wait list. `sync_marks` in
`decisions/waits.rs` marks every worker on the PC that is blocked or
has a saved wait, and clears every other worker's mark. So
`hub unflag` leaves the mark of a session that still asks a question.
`hub watch` runs the same sync each minute, which is why a mark with
nothing behind it goes away on its own. A hub's own row is different:
only `hub flag` and `hub unflag` mark and clear it.

After the mark, the command sets the "go to" list.
`sync_go_to_list` in `layout/sidebar.rs` sets every entry on this
machine from scratch, so the list never keeps a stale entry. The watch
runs it too, which puts back the hubs and the desk after a Herdr
restart drops them.

`hub gather` and `hub desk` share one order: the workspaces of the
kanban hubs at the top, then the desk, then the other hubs'
workspaces. A kanban hub is a hub the user works the kanban board
with, named like `kanban-hub-13`.
`hub handoff`, `hub adopt` and `hub auto now` gather as well, so no
hub has to run `hub gather` after a new hub starts.

The [sessions](sessions.md) capability respects the desk. It never
closes or parks a session there, since the user put it there.

## Where it lives in the code

The capability folder is `hub/src/layout/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub flag` | `hub/src/commands/layout/flag.rs` | `layout/needs_you.rs` |
| `hub unflag` | `hub/src/commands/layout/unflag.rs` | `layout/needs_you.rs` |
| `hub desk` | `hub/src/commands/layout/desk.rs` | `layout/sidebar.rs` |
| `hub gather` | `hub/src/commands/layout/gather.rs` | `layout/sidebar.rs` |
| `hub go` | `hub/src/commands/layout/go.rs` | `layout/sidebar.rs` |
| `hub restore` | `hub/src/commands/layout/restore.rs` | `layout/sidebar.rs` |

`hub/src/commands/layout/desk.rs` also holds the `add`, `rm` and
`move` steps of `hub desk`. The tests are in
`hub/tests/hub/commands/layout/`.

## What it saves

Most of what layout changes lives in Herdr, not in a file: the marks,
the "go to" list, the desk workspace and the order of the sidebar.

- A flag wait for each flagged session, in `hub/session-waits.json`
  in the state folder. `hub flag` and `hub unflag` write it through
  `decisions/waits.rs`, and the wait list reads it.
- `session-waits-log.jsonl` beside that file, which keeps each
  replaced flag text and each reason given to `hub unflag`.

## Related pages

- [hub dictionary](../reference/dictionary.md#sessions), for desk,
  mark and front hub.
- [The wait list and the marks](wait-list.md), for why the marks
  follow the wait list.
- [What changed from the Python
  hub](python-hub.md#the-sidebar-and-the-screen), in its section on
  the sidebar and the screen.
- [Decisions](decisions.md), which builds the wait list.
- [Sessions](sessions.md), which never closes a session on the desk.
- [hub full help](../reference/full-help.md), for each command's output.
