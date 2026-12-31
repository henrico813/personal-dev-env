# Starting a card from the phone

`/qt` is a regent command that lists the todo cards and starts one. The
`s` key on a card's details page in `hub board` does the same. This
page explains what the feature is, why it exists, which outside idea it
follows and why `hub` needs it. For the board keys, read
[hub full help](../reference/full-help.md#hub-board).

## What it is

`/qt` lists every todo card with its readiness: `rdy` is ready, `wait`
waits on another card, and `crit` needs criteria. On a card, `s` runs
`hub start --dry-run` to read the model a worker would run on. A
confirm line then names the card, its project and the model. `Enter`
runs `hub start` with exactly those.

Enter counts only after the confirm line has shown for a second, so
an Enter typed ahead starts nothing. In `/qt`, `Esc` cancels. In
`hub board`, any key other than Enter cancels, and Enter also needs a
short pause with no other input before it.

A card that cannot start shows the reason `hub start` gives instead.

## Why it exists

`hub start` is a command. Starting a ready card from the phone should
take one key, after seeing exactly what will run.

## The idea it follows

Some software factories show a frozen preview of what a task will
run before it starts, and then run only that. The confirm line
follows that idea: it shows what will run, then runs only that.

## Why `hub` needs it

This is the manual form of a pickup queue, on the same code path. The
user can start cards by hand and see the same checks that a queue will
use, before anything starts by itself.
