# Starting a card with hub start

`hub start KEY` starts the worker of a todo card with one command. This
page explains what the feature is, why it exists, which outside idea it
follows and why `hub` needs it. For the flags, read
[hub flags](../reference/flags.md). For the exit codes, read
[hub commands](../reference/commands.md#start).

## What it is

`hub start` reads the card and refuses unless the card is todo, has
acceptance criteria, and has every `depends_on` card done. It also
refuses a paused card, since a new handoff would drop what the paused
session left. It finds the card's repository in `hub-projects.toml`,
asks `pde_route.py` for the model, writes a handoff from a fixed
layout, and then does what `hub launch` does. The handoff holds no
date, model or run folder, so the same card and project give the same
handoff text.

`--role plan` starts a worker that writes the plan and builds nothing.
`--dry-run` prints the handoff and starts nothing.

## Why it exists

A worker started from a card needed a handoff written by hand, and a
hub session spent its own tokens on it.

`hub start` is one command that does the same steps the same way, and
runs no model of its own.

## The idea it follows

In a simple software factory, the owner starts a task in five steps
by hand: create it, approve it, claim it, set it up and start it. All
five run on one clone of one project.

`hub start` does those steps in one command, for a card in any project
named in `hub-projects.toml`.

## Why `hub` needs it

A factory that picks up work by itself needs one start that costs no hub
tokens and needs no hub session. `hub queue add` refuses the cards
`hub start` refuses, and the phone's start key and `/qt` can call this
same command. Everything that starts a card then follows the same
checks.
