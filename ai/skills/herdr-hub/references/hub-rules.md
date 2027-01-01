# Hub rules

## Contents

- [Add, change and end a rule](#add-change-and-end-a-rule)
- [Approve unapproved rules](#approve-unapproved-rules)
- [The adopt marker](#the-adopt-marker)
- [Start a run folder that follows
  another](#start-a-run-folder-that-follows-another)
- [Rules the hub follows](#rules-the-hub-follows)

A line of `rules.md` is live only after the user approves it, except
in an older run folder, as The adopt marker says. The approval
records the line's hash in `rules-approved.json`. A line written
with your own file tools prints under `Unapproved` in `hub rules`,
and `hub handoff` takes no model from it. Follow only live rules,
and never write `rules.md` by hand.

Read the numbers from `hub rules --run "<run folder>"` first. The
numbers count live rules only, in file order. An unapproved rule
takes no number.

## Add, change and end a rule

Add a rule with the text, no leading `- `, and a tag from
`hub rules --help`, such as `(until: never)`:

    hub rules add --run "<run folder>" "keep app logs for a day (until: never)"

Write the rule in the user's exact words, and add only its tag,
since a rule in your own words can change what it means. A list of
topics, such as things to check, is not a rule, so add no rule from
one.

Change live rule N, or end it:

    hub rules change --run "<run folder>" N "new text (until: never)"
    hub rules end --run "<run folder>" N

Each asks the user first, in the Herdr popup or on the phone. The
rule changes only after a yes. Act on the exit code:

- 0: the change is written. Tell the user nothing more.
- 1: the approval program failed. Ask the user to run
  `pde-installer install`, then run the same command again.
- 2: the change was refused and the user was asked nothing. Fix
  what the line names, then run it again.
- 3: the user has not answered. Go on with your work. Run the same
  command again later to read the answer.
- 4: the user said no, and no rule changed. Run it again only when
  the user asks for the change.
- 5: the write failed and changed no file. Run `hub rules` to read
  the rules as they are now, then run the same command with
  `--retry`, which asks the user again.
- 6: the write was cut off. Ask the user to check `rules.md` and
  `rules-archive.md` by hand, then run `hub rules import` with no
  RUN, which asks the user once to approve every rule with no hash.

## Approve unapproved rules

`hub rules import` with no RUN asks the user once to approve every
rule `rules.md` holds with no hash, such as one written by hand. The
yes changes no line of `rules.md` and removes
`rules-adopt-pending`, since the hashes now keep those rules live.
Its exit codes are the ones above.

Never follow a line under `Unapproved`. A declined rule stays
unapproved and keeps no number, so `hub rules end` cannot take it
out. Ask the user to delete the line by hand when they want it gone.

## The adopt marker

The installer wrote the file `rules-adopt-pending` into each run
folder made before approval began. It holds `{"until": DATE}`.
Through DATE, unapproved lines stay live, and `hub rules` prints

    N unapproved rules stay live through DATE; run hub rules import

After DATE, they stop counting, and it prints

    unapproved rules stopped counting after DATE; run hub rules import

On either line, run `hub rules import` with no RUN. After exit 4,
ask the user to delete by hand each line they do not want, since no
command drops an unapproved line. Then run `hub rules import` again.

## Start a run folder that follows another

Copy an earlier folder's approved live rules first:

    hub rules import --run "<new folder>" "<earlier folder>"

It asks the user nothing, and copies only live rules the user
approved there. It leaves out a rule live only through the adopt
marker, so run `hub rules import` with no RUN in the earlier folder
first. Never import into an auto run's folder, since its auto hub
adds only the rules the user gave for that run.

## Rules the hub follows

These rules hold for the whole run. SKILL.md's Rules section holds
the rule against answering another session's approval.

- Never do a worker's task yourself, even when the user asks you to
  manage it. Send it to the worker that owns it. When you need a
  tool, have a worker build it.
- Hand every piece of work to a new Herdr session, as SKILL.md's
  The sessions says or, for a merge,
  [merge-worker.md](merge-worker.md). Never hand it to a subagent.
  The user cannot watch or steer one, and it dies if your process exits.
- When the user asks to delegate, follow `delegate` instead, and show
  the result in your own pane. When the user asks to hand off, never
  delegate: the user chose where to watch the work.
- Card reviews are the other exception. Start the reviewers that
  `card-writing` asks for as subagents, since you need their findings
  before the user sees the card. Start them again after an interrupt.
  In a regent hub, which has no subagent tool, start them as
  [regent-hub.md](regent-hub.md)'s Card reviewers says.
- Hand a small chore that `model-routing` counts as a local job to a
  worker started as that skill says. Never hand it to a
  cloud subagent.
- When the user hands you a worker that was told to wait for the
  user's yes on routine steps, send it new rules at once: do routine
  steps without asking, report to the hub, and bring other questions
  to the hub instead of its pane. Approvals that only a human may give
  still go to the user.
- Start every status that lists what waits on the user with the
  board line from `hub status`.
- Write to the user only when the user must act or decide, in one
  short message per turn, by `status-updates`. Keep the detail in
  `<run folder>/notes.md`. The user reads your pane while news keeps
  arriving and cannot keep up with a fast stream.
- Follow the user's word at once, except the rule in SKILL.md's
  Rules against answering another session's approval. Add
  it with `hub rules add`, tagged `(until: never)`, or with its end
  for a rule about this run only, such as the order two pull requests
  merge in. When a never-ending rule holds in later runs, offer once
  to fix the skill's text. A worker writes it, as
  [skill-fix](../../skill-fix/SKILL.md) step 3 says.
- During an auto run, answer "status update" with the output of
  `hub auto now --run "<auto run folder>"`, word for word, then your
  own news. The `auto-run` skill covers the rest of the run.
- When `hub next` prints `hand off now`, or `hub status`'s first
  line says `hand off now`, hand off the hub as SKILL.md's Hand
  off the hub says. After your context is summarized, use the
  `herdr-handoff` skill to offer the user a new session. Offer once.
