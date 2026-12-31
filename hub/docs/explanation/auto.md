# Auto: work approved cards without the user, in auto runs

The auto capability runs the steps of an
[auto run](../reference/dictionary.md#auto-runs). An auto run is a hub
with its own run folder that works a list of cards the user approved,
without the user, until each card stops at a pull request or a
question. This page explains how its steps work together and where its
code is. For what each step prints, read
[hub full help](../reference/full-help.md).

## What it does

`hub auto` has four steps, in this order. The front hub runs the first
three before the auto run starts. The auto hub and the front hub both
run the fourth.

1. `hub auto todo` writes the cards ready to start to `todo.md` and
   prints them.
2. `hub auto check` checks the auto run's list of cards, `run.md`,
   against the cards' stages. It prints how many cards will run, or
   one line per problem.
3. `hub auto approve` saves the user's approval. It saves nothing
   unless the user's reply is `approve run N` for this auto run. With
   `--given`, the reply passes instead when it names every card under
   `## Run` and no other card.
4. `hub auto now` writes and prints the auto run's status brief: one
   line per card, and each open question on a card of the auto run.

The capability also tells whether an approved auto run has stalled. An
auto run has stalled when no card's worker makes progress for 15
minutes (`QUIET_AFTER` in `auto/stall.rs`) while some card is not
done.

## How the parts work together

The list starts as `run.md` in the auto run's folder. It names the
cards under a `## Run` heading, and only those cards are worked. Cards
the user must handle by hand go under their own heading.

`commands/auto/auto.rs` holds all four steps and calls the matching
function in `auto/mod.rs`. `hub auto check` reads each card's stage
through `card`, so a card that moved since the list was written is
caught before the user approves. `hub auto approve` then writes
`approved.md` with the list and the user's own words. That file is
the run list from then on. `hub auto now` refuses to go on without it
and prints `the run is not approved; start nothing`.

The steps do not start workers. The auto hub starts each card's worker
through the [sessions](sessions.md) capability, and reads the workers'
reports as any hub does.

`auto/stall.rs` finds a stall in two steps. The first reads only Herdr
and the run folder, so it is cheap. The second reads the cards, which
is slow, so it runs only when an alert may be due. `hub auto now`
prints a stall, and `hub watch` in the [watch](watch.md) capability
sends it to the phone.

Unlike other commands, the `auto` steps never search for a run folder.
They take the folder from `--run`, else from `HUB_RUN`. In a hub's
own pane `HUB_RUN` names that hub's folder, so pass `--run` there.

## Where it lives in the code

The capability folder is `hub/src/auto/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub auto todo` | `hub/src/commands/auto/auto.rs` | `auto/mod.rs` |
| `hub auto check` | `hub/src/commands/auto/auto.rs` | `auto/mod.rs` |
| `hub auto approve` | `hub/src/commands/auto/auto.rs` | `auto/mod.rs` |
| `hub auto now` | `hub/src/commands/auto/auto.rs` | `auto/mod.rs`, `auto/stall.rs` |

The tests are in `hub/tests/hub/commands/auto/`.

## What it saves

Everything is in the auto run's own run folder.

- `todo.md`, the cards ready to start. `hub auto todo` writes it.
- `approved.md`, the run list with the user's approval.
  `hub auto approve` writes it. Other commands tell an auto run's
  folder from a front hub's by this file.
- `brief-now.md`, the status brief. `hub auto now` writes it.

`run.md` is written by the front hub, not by `hub`.

## Related pages

- [hub dictionary](../reference/dictionary.md#auto-runs), for run list
  and auto run, and its Watch section for stall.
- [Watch](watch.md), which sends a stall to the phone.
- [Sessions](sessions.md), which starts each card's worker.
- [Presence](presence.md), for whether the user is away during an
  auto run.
- [hub full help](../reference/full-help.md), for each step's output.
