# Board: the full-screen view of cards, questions and sessions

The board capability is `hub board`, a full-screen view of the user's
cards, sessions and machine gauges, sized for a phone first. It draws
one [board reading](../reference/dictionary.md#board) at a time, and
gives the same reading to agents and to the phone as JSON. This page
explains how its parts work together and where its code is. For the
keys, flags and output, read [hub full help](../reference/full-help.md).

## What it does

It shows the board. `hub board` opens on a first screen of five
blocks: what waits on the user, what happened since the last visit,
what is at work, what is in review and how many todo cards can start.
Six pages open over it with keys 1 to 6. Each page holds groups, and
each line of a group is an item.

It lets the user act. From the board the user jumps to a session,
starts a todo card's worker, and runs the tidy pass on the sessions a
dialog lists.

It serves agents and the phone. `hub board --json` prints one board
reading, trimmed to what regent shows on the phone in its board strip
and answer screen. Regent is the Pi extension a hub runs in.
`--dump` and `--control` show a page as a list of elements, and
`--control` takes one step per line, such as a tap, and prints the
screen after each. `--listen` and `--send` let an agent drive the
board the user watches.

## How the parts work together

Follow one board reading. `commands/board/board.rs` reads the flags
and calls `run_board` in `board/mod.rs`, or the function for the mode
the flags ask for. `read_board_reading` in `board/queue.rs` gathers
the reading through the same steps as `hub status`: the cards, the
sessions with their lifecycle states, the pull requests, the wait list
and the events since the last visit. The session facts come from the
[sessions](sessions.md) capability and the wait list from
[decisions](decisions.md).

For each active or in-review card whose worker runs on this PC, the
read also asks git how the card's branch stands against the
repository's default branch. `read_base_check` in `board/queue.rs`
finds the card's worktree, and `read_merge_tree_state` in
`external/git.rs` compares the two from local refs, with no fetch. Page 5 shows the
result as `behind` or `conflict (N files)` with the card's pull
request, [card state](card-state.md) turns it into a step, and the
[watch](watch.md) scan hands the rebase to the card's hub. In a large
repository the check costs about 30 ms of git calls per card, and one
`git worktree list` per repository. Its `git merge-tree` writes loose
objects that `git gc` prunes, and changes no branch, index or file.

`derive_card_state` in `board/card_state.rs` then works out each
card's state and next step. It uses only the facts the reading already
holds, and reads no file and no clock. `board/groups.rs` sorts the
reading into groups and writes each item's words.
`board/glance.rs` draws the first screen, and `board/draw.rs` and
`board/sessions.rs` draw the pages.

`board/view.rs` keeps what the board shows and changes it on keys,
wheel turns and taps. It never touches the terminal, so the print,
dump and control modes draw the same frame the user sees.
`board/elements.rs` lists each thing on a page that can be tapped, so
an agent taps what the user taps.

A reading can take half a minute, since it calls Herdr, `card` and an
agent program. So a second thread reads every 10 seconds while the
first thread draws and takes keys. The live board saves each reading
and draws the last saved one while its first read runs.

On the live board, opening a card's details page reads that card's
note and its [timeline](history.md) on a thread of its own, through
`build_timeline` in `history/card_events.rs`. It reads them each time
the page opens, and never on the 10-second read.

The SINCE YOU LEFT block lists what happened since the user's last key
or tap on the board. It does not read [presence](presence.md). Only
the live board saves that time. The JSON, print, dump and control
modes read it and never write it, so an agent's look at the board does
not hide news from the user.

## Where it lives in the code

The capability folder is `hub/src/board/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub board` | `hub/src/commands/board/board.rs` | `board/mod.rs` |
| `hub board --json` | `hub/src/commands/board/board.rs` | `board/board_json.rs` |
| `hub board --dump`, `--control` | `hub/src/commands/board/board.rs` | `board/control.rs` |
| `hub board --listen`, `--send` | `hub/src/commands/board/board.rs` | `board/listen.rs` |

The tests are in `hub/tests/hub/commands/board/` and
`hub/tests/hub/board/`.

## What it saves

All of it is in the state folder, since the board reads every hub's
run folder.

- The time of the user's latest key or tap, which `board/seen.rs`
  keeps. Only the live board writes it.
- The last reading of the live board, which `board/snapshot.rs` keeps.
- The socket `hub/board.sock`, while a board listens for steps.

## Related pages

- [hub dictionary](../reference/dictionary.md#board), for board
  reading, page, group, item, element and SINCE YOU LEFT.
- [Card state and next step](card-state.md), for what each card state
  means and why the board derives it.
- [The queue page of the board](board-queue-page.md), for the page of
  todo cards.
- [The board on the phone](board-on-phone.md), for the board strip and
  `/board` in regent, which draw from the reading `hub board --json`
  prints.
- [Starting a card from the phone](start-from-the-phone.md), for the
  key that starts a todo card's worker.
- [Decisions](decisions.md), which builds the wait list.
- [Sessions](sessions.md), which works out each session's state.
- [hub full help](../reference/full-help.md), for each key and flag.
