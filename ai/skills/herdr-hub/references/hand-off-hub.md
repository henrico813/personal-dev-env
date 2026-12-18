# Hand off the hub

Read this when you hand the hub to a new session.

When you hand the hub to a new session, write its handoff with
`herdr-handoff`, holding only the run's state. First put each
question that waits on the user on its card with `hub ask`, as
Questions for the user says, so the new hub reads it from
`hub brief`. Copy into the handoff only a question that no card
could hold, which you asked in your own message. Never paste
`hub brief` output into the handoff: a copied question stays in the
next hub's list after the user answers it. The new hub runs
`hub brief` itself and checks each question and task as Questions
for the user says before its first reply. First move ended rules to
`rules-archive.md` in the run folder:

    hub rules prune --run "<run folder>"

Then start the new hub with:

    hub handoff --run "<run folder>" <name> <handoff file>

The handoff still runs when it warns of more than 40 live rules. Then
ask the user which rules to end, and set each one's tag to a past
date, such as `(until: 2026-01-01)`, so the next prune archives it.

Name it as Sidebar names says, with `<n>` one higher than yours, such
as `kanban-hub-14` after `kanban-hub-13`.

It starts `<name>` in a tab of your workspace, in the program you run
in. To start the next hub in the other program, add
`--harness opencode` or `--harness regent`. A regent hub, as SKILL.md's
Wake on news defines it, always passes `--harness`: `regent`, or
`opencode` when the user wants the next hub in OpenCode. It passes
`--harness regent` even to stay in regent, since an older `hub`
without the `--harness` option starts every next hub in OpenCode.
Such a `hub` refuses the option and starts nothing. You then stay the
hub: tell the user, who updates `hub` with `pde-installer update`. A
regent hub that stays in regent runs:

    hub handoff --run "<run folder>" --harness regent \
      <name> <handoff file>

A next hub in OpenCode gets the model of the last `--model '...'` line
in `rules.md`. A next hub in regent gets the model of the last
`--regent-model '<provider>/<model>#<effort>'` line. For the Claude
models your OpenCode hubs use, the provider is `claude-bridge`:

    --regent-model 'claude-bridge/claude-opus-5-5#medium'

When `rules.md` has no line for the next hub's program, or its
`--regent-model` line has no effort after `#`, `hub handoff` exits 3
and starts nothing. Ask the user for the model, then add the line
yourself in the form above. The new hub's tab gets `HUB_RUN` set to
the run folder. `hub handoff` checks its inputs before it starts
anything.

Before it sends the handoff, `hub handoff` writes your review
handoff. When you run in Pi, it writes no review handoff, since
`session-review` reads only OpenCode sessions, and prints instead:

    no session review: session-review cannot read a pi session yet

It adds to the new hub's handoff that `hub clean` closes your tab once
you are idle. When it wrote your review handoff, it also adds that
`hub next --start-reviews` starts that review if the user asks for it.
It then reads back the reasoning effort of the new hub's first reply.
Tell the user the effort it printed, never one you assume. When it
exits 3 with `started <name>, but`, the new hub runs: tell the user,
who can switch its effort in that session, and never run
`hub handoff` again.
