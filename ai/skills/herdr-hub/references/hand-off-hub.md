# Hand off the hub

Read this when you hand the hub to a new session.

When you hand the hub to a new session, write its handoff with
`herdr-handoff`, holding only the run's state. First put each
question that waits on the user on its card with `hub ask`, as
Questions for the user says, so the new hub reads it from
`hub brief`. Save a question that no card could hold with
`hub ask --session`, as Questions for the user says too, so the new
hub reads it from `hub waiting`. Copy no question into the
handoff, since each one is saved. A session flagged with `--machine`
has no saved wait, so give the handoff one line on what each such
session waits on. Never paste
`hub brief` output into the handoff: a copied question stays in the
next hub's list after the user answers it. The new hub runs
`hub brief` itself and checks each question and task as Questions
for the user says before its first reply. Write into the handoff that
before your tab closes, the new hub reads your last message with
`herdr agent read <old hub> --source recent-unwrapped --lines 40` and
repeats what still applies (outside the waits `hub waiting` lists) in
its own first reply, after dropping settled items, so closing your tab
loses nothing unread. First move
ended rules to
`rules-archive.md` in the run folder:

    hub rules prune --run "<run folder>"

Then start the new hub with the command below. A regent hub adds
`--harness`, as [regent-hub.md](regent-hub.md)'s Hand off says.

    hub handoff --run "<run folder>" <name> <handoff file>

The handoff still runs when it warns of more than 40 live rules. Then
ask the user which rules to end, and end each one with
`hub rules end`, as [hub-rules.md](hub-rules.md) says.

Name it as Sidebar names says, with `<n>` one higher than yours, such
as `kanban-hub-14` after `kanban-hub-13`.

It starts `<name>` in a tab of your workspace, in the program you run
in. To start the next hub in the other program, add
`--harness opencode` or `--harness regent`.

A next hub in OpenCode gets the model of the last live `--model '...'`
rule. A next hub in regent gets the model of the last live
`--regent-model '<provider>/<model>#<effort>'` rule. For the Claude
models your OpenCode hubs use, the provider is `claude-bridge`:

    --regent-model 'claude-bridge/claude-opus-5-5#medium'

When no live rule gives a model for the next hub's program, or its
`--regent-model` rule has no effort after `#`, `hub handoff` exits 3
with no `started` line and starts nothing. When its error says to run
`hub rules import`, run it with no RUN, as [hub-rules.md](hub-rules.md)
says. Otherwise ask the user for the model, recommending the reasoning
effort `model-routing`'s `hub` kind sets, then add it as one rule
with `hub rules add`, such as:

    --regent-model 'claude-bridge/claude-opus-5-5#medium' (until: never)

Run `hub handoff` again once `hub rules` prints the rule as live. The
new hub's tab gets `HUB_RUN` set to the run folder. `hub handoff`
checks its inputs before it starts anything.

Before it sends the handoff, `hub handoff` writes your review
handoff. It adds to the new hub's handoff that `hub clean` closes
your tab once you are idle, and that `hub next --start-reviews` starts
that review if the user asks for it.
It then reads back the reasoning effort of the new hub's first reply.
Tell the user the effort it printed, never one you assume. When it
exits 3 with `started <name>, but`, the new hub runs: tell the user,
who can switch its effort in that session, and never run
`hub handoff` again.
