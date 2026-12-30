# The away state

Read this when the user says they are away or back, before you ask
a question while the user is away, and when another session's step
depends on whether the user is away.

The away state says whether the user is away, and since when. `hub`
saves one state for the whole machine, and every hub on it reads
that state. So no hub and no worker needs a copy.

## Save it

- When the user says they are away, run `hub away`. It prints
  `Away since 17:51.`, then the open questions that can become picks,
  as Questions while the user is away says.
- When the user says they are back, run `hub back`. It prints the
  picks, which `hub picks --help` explains. Show those lines to the
  user.
- Only a hub runs them, and only when the user says so.
- When the user names the time they will be back, save no end time,
  since `hub away` keeps none. The away state ends when the user
  says they are back.

## Read it

Read the away state only on the first line of `hub status`. It says
`user here` or `user away since 17:51`, and gives the date too when
the user went away on an earlier day:

    hub status --run "<run folder>" | head -n 1

A worker reads it with the same command, and saves nothing.

## Keep it nowhere else

Never write the away state, or the time the user will be back, into
`rules.md`, `notes.md`, an auto run's `common.md`, a handoff or any
other file, by hand or with `hub note`. Such a line reaches only that
file's readers, and it stays after the user is back.

- `hub handoff` adds the away state to the next hub's handoff by
  itself, so add none.
- Send no session a message that the user is away. A session whose
  step depends on the away state reads it when that step comes.
- When a worker's step depends on the away state, its handoff names
  `hub status`, never the state.
- When a worker's step waits for the user to be back, tell it with
  `hub send` once `hub back` ran.

## Questions while the user is away

While the user is away, the work goes on with each recommended
choice instead of waiting. Only the questions the list below names
wait. A pick is an Open Questions item with a `Pick:` line: its work
goes on with that choice until the user answers, and `hub back`
lists it.

- While the user is away, `hub ask <key> <question file>` files the
  question as a pick when its `Recommended:` line names one choice.
  The line it prints then ends `, and goes on with pick A`. A worker
  that ran it builds on that choice; when you ran it, send it.
- Send each pick's choice, saying it is a pick, and the user's answer
  to a pick, to the card's worker with `hub send`. For a card on an
  auto run, send it to the auto hub instead, as auto-run's "During
  the run (front hub)" says.
- A question about any of these waits for the user: a merge, an
  approval tap, a delete of the user's data, a secret or sign-in
  step, a change to how saved data is laid out, or a change to
  `rules.md`. An approval tap is any `pde-gh-write` request, such as
  one to open or edit a pull request.
- Ask such a question with
  `hub ask --wait <reason> <key> <question file>`. The reason is
  `merge`, `approval`, `delete`, `secret`, `data-shape` or `rule`.
- Pass `--wait` on such a question whether or not the user is away.
  It adds a `Held:` line with the reason to the card's item, so the
  question stays a plain one when the user goes away later.
- Decide from what the question asks whether it must wait, since no
  tool checks it. When you are unsure, pass `--wait`.
- A question whose `Recommended:` line names no single choice waits
  too, and `hub ask` says so. So does a question saved with
  `hub ask --session`, since no card holds it.
- `hub away` also lists each open question that can go on with its
  recommended choice, such as
  `- DEMO-KB-007 Q3 Deploy tonight? (pick A)`. Run
  `hub picks add <key> Q<n>`, with the card number the list shows, on
  each one that need not wait, then send each choice. The list leaves
  out a question asked with `--wait`, and `hub picks add` refuses it.
- A pick is never the user's answer, and `hub back` lists only what
  nobody answered. So never record a pick's choice yourself, with
  `hub answer` or in a card's Decisions.
- A rule that says to take each recommendation is not the user's
  answer to a question, so file the question as a pick while away.
- `hub back` and `hub picks` number the picks `P1` to `P9`. When the
  user answers one with a reply key, such as `P2B`, run
  `hub answer P2 "B"`, show its echo line, and send the answer as
  above, since a changed pick changes the work.
- When you filed a pick that must wait, remove it with
  `card edit <key> "Open Questions" Q<n> --remove`, ask it again
  with `--wait`, and tell the worker with `hub send` to stop building
  on that choice.
