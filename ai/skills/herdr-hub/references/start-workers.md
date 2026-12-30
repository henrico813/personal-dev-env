# Start a worker

Read this before you start a worker that reports to you. `hub start`
starts the worker of a todo card, and `hub launch` starts every other
worker.

## Contents

- A todo card
- When it refuses the card
- When the start fails after the move
- A shared workspace
- Every other worker
- What both commands do

## A todo card

    hub start --run "<run folder>" <KEY>

`hub start` writes the handoff from the card and from the row of the
card's project in `~/.config/pde/hub-projects.toml`, so you write no
handoff. It runs the `model-routing` script for the worker's model
itself. That call is the pick that `ai/AGENTS.md` asks for before any
agent starts, so you run no script for this worker. It then starts
the worker as `hub launch` does, named `<key in lower case>-<role>`,
such as `demo-007-impl`.

The handoff holds what the card and that row hold, plus fixed rules
for working under a hub. It names no skill for the card's job; only
its pause rule names one, `herdr-handoff`. When the user has their
own name for the job, such as "session review", put that name and the
skill for it in the card's Decisions before the start, since the
handoff copies that section:

    card add <KEY> Decisions "<name>: load the <skill> skill"

- `--role plan` starts a worker that writes the card's plan and
  builds nothing. Without it the role is `impl`: it builds the card.
- `--model <model>` skips the script inside `hub start`. Pass it only
  for a model the user named. Get its name from the `model-routing`
  script, as that skill says, and pass what the script prints. The
  next pick after a model failed goes with `hub launch`, as When the
  start fails after the move says, since the card is active by then.
- `--dry-run` prints the handoff and starts nothing. It prints a
  handoff only for a card that passes the rules under When it refuses
  the card.

One todo card is the exception: a card that a handoff paused. Its Log
holds the note `Paused; handoff <path>`, so `hub start` refuses it and
names that handoff. Start it as Every other worker says.

### When it refuses the card

`hub start` exits 3, starts nothing, and prints one line that says
why, such as `not todo`, `no criteria`, `waits on <KEY>`,
`paused; handoff <path>` or `project not mapped`. The line also says
what would fix it. Criteria, `depends_on` and the projects file are
the user's, so change none of them.

Only a refusal the user must settle becomes a question:

- `no criteria`.
- `waits on <KEY>`, when that key names no card or a dropped card.
- `project not mapped`.

Put it on the card with `hub ask`, as Questions for the user of
SKILL.md says. For `not todo`, and for a card that waits on a card
still in work, ask nothing and start nothing, since nothing waits on
the user. Start the waiting card once the other card is done.

The line `handoff exists` names a file that already has the
handoff's name and holds other text. Never delete or replace it. When
it is the handoff the card needs, start the card from it with
`hub launch`. Otherwise move it away and run `hub start` again.

Any other failure before the card moves, such as a failure of the
`model-routing` script, leaves the card in todo with no worker, so
fix what its line names, or ask the user when the fix is the user's
to make, and run `hub start` again.

### When the start fails after the move

A start that fails between the card's move and the worker's start
prints
`wrote <handoff> for <model>, moved <KEY> to active, but <reason>`.
The card is active now, so `hub start` refuses it. Start the worker
with `hub launch` instead, with the handoff the line names. Run it
from the folder under `Repository` in that handoff, since
`hub launch` opens the worker in the current folder:

    cd <repository folder>
    hub launch --run "<run folder>" <name> <handoff> --model <model>

`<name>` is the worker's agent name, as above. `<model>` is the
model the line names, or, when that model failed, the next pick that
`model-routing` gives.

A line that begins `wrote <handoff> for <model>, started <name>` and
ends in `but <reason>` is a start that failed after the worker
started. The worker runs, so start no second one. Between those two
parts the line lists each later step that finished. The steps run in
the order below, and the start stops at the first one that fails, so
that step is the first one the line does not list. Do it and each
step after it by hand, in this order:

1. `recorded the worker`: the run has the worker on record, so the
   watch watches it. Run `hub adopt --run "<run folder>" <name>`.
2. `sent the handoff prompt`: the worker has its first message, which
   tells it to read the handoff. Send it:

       hub send --run "<run folder>" <name> \
         "Read the handoff at <handoff> and follow it. Load each skill it names when it says."

3. `added the card note`: the card's Log names the handoff. Run
   `card note <KEY> "Handoff <handoff>"`.
4. `linked the session`: the card holds the worker's session. Run
   `card link <KEY> --session <name>`.
5. `wrote the notes line`: the run's `notes.md` says what started.
   Keep the `(` after the name, since `hub clean` finds the
   worker's name in front of it:

       hub note --run "<run folder>" \
         "started <name> (by hand) from <handoff>"

### A shared workspace

`hub start` takes no `--workspace`, so its worker opens in the card's
own workspace. For a card that shares a workspace, write the handoff
with a dry run to a file. Then start the worker from that file. Run
both commands from the folder that `repo` names in the row of the
card's project in `~/.config/pde/hub-projects.toml`:

    hub start --run "<run folder>" <KEY> --dry-run > <file> &&
      hub launch --run "<run folder>" <name> <file> \
        --workspace <label> --model <model>

`<file>` is a path that does not exist yet, in the folder where
`herdr-handoff` saves a handoff, since `>` empties a file that is
already there. The `&&` runs `hub launch` only after a dry run that
succeeded, since a refused dry run leaves an empty file. Remove that
file before you try again. `<model>` is the pick of the
`model-routing` script.

## Every other worker

`hub start` refuses these workers or cannot write what their
handoff holds, so each starts with `hub launch`:

- Work with no card.
- A card that is not todo, such as an active card whose worker
  stopped.
- A successor, whose handoff the worker it replaces writes.
- A todo card that a handoff paused. Pass the path its `hub start`
  refusal printed as `<handoff>`, and write no new handoff, since a
  new one would drop what the paused session left.

For the other workers, write the handoff as `herdr-handoff` says,
with you as its one owner. Start each worker with:

    hub launch --run "<run folder>" <name> <handoff> --model <model>

`<name>` is the worker's agent name, `<handoff>` the handoff file and
`<model>` the `model-routing` pick. `hub launch` opens the worker in
the current folder, so run it from the folder the worker belongs in,
such as the repository of its work.

An auto run's workers start as `auto-run` says.

## What both commands do

Each opens the worker's tab as Sidebar names of SKILL.md says, starts
the agent with `HUB_RUN` set, sends the handoff and records the
worker for the watch. A todo card moves to active first. The worker
reports to `<run folder>/report-<name>.md`.
