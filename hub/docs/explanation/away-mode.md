# Away mode

Away mode lets the agents keep working while the user is not there to
answer questions. This page explains what it is, what it gives the
user, why it exists and how it helps, with one night away as an
example. For the exact output of each command, read
[hub full help](../reference/full-help.md#hub-away).

## Words this page uses

- A hub is the agent session that the other sessions report to. The
  user talks to the hub.
- A worker is a session that does the work of one card.
- A card is one piece of work on the kanban board, such as a bug fix.
- A question is something only the user can decide. `hub ask` saves it
  on the card with its choices, a `Recommended:` line that names the
  choice the asker would take, and an `If no reply:` line.

## What it is

The user tells the hub when they leave and when they return. The hub
runs `hub away` for the first and `hub back` for the second. Between
the two, the user is away.

`hub` saves this as one state for the whole PC, and every hub and
worker on it reads the same state. Only the user's word starts or ends
it. A message the user types while away does not end it, and a state
file that cannot be read counts as the user being here.

While the user is away, a new question does not stop its work. `hub
ask` files it as a pick. A pick is a question whose work goes on with
the recommended choice until the user answers. On the card it is the
same question with one more line, such as `Pick: A`.

A pick is not an answer. The question stays open, and nobody records
the choice as the user's decision. When the user is back, `hub back`
lists every pick, and the user keeps or changes each one.

## What still waits

Some questions wait for the user even in away mode, since a wrong
choice is costly or cannot be taken back:

- a merge of a pull request,
- an approval tap, such as a request to open or edit a pull request,
- a delete of the user's data,
- a secret or a sign-in step,
- a change to how saved data is laid out,
- a change to the user's standing rules.

The session that asks names the kind with `hub ask --wait`, such as
`hub ask --wait delete`. `hub` then files a plain question and keeps
the kind on the card in a `Held:` line. Because of that line, no later
command turns the question into a pick, and the wait list shows the
question with `Waits for you: delete.` under its title.

No program reads a question to find its kind. The asker decides, and
passes `--wait` when unsure.

Three more kinds of question wait:

- A question whose `Recommended:` line names no single choice. There
  is no choice to go on with.
- A question that no card can hold, saved with `hub ask --session`.
- A question asked before the user left. `hub away` lists the ones
  that could go on, and the hub turns each one that need not wait into
  a pick with `hub picks add`.

## Why it exists

Before away mode worked this way, every question stopped its work
until the user answered. A question asked ten minutes after the user
left cost the whole night, even when the asker's recommendation was
the choice the user would have made.

So a pick needs no flag while the user is away. The asker names only
the questions that must wait.

## What it gives the user

- Work that goes on overnight instead of stopping at the first
  question.
- One list on return, from `hub back`, of every choice made without
  them. Nothing is decided out of sight.
- The last word on each choice. A reply such as `P1B` changes a pick,
  and the hub tells the worker, which changes the work to match.
- The same stops as before for the costly kinds listed above.

## A night away

At 19:40 the user tells the hub they are leaving. The hub runs
`hub away`, which prints `Away since 19:40.`

At 21:10 a worker needs a name for a new flag. Its question has two
choices and recommends the first. `hub ask DEMO-KB-007 question.md`
prints:

    DEMO-KB-007 asks 'Which name for the new flag?', and goes on with pick A
    The user is away, so the work goes
    on with A until the user answers.

The worker builds with choice A.

At 23:30 another worker wants to delete old log files. It runs
`hub ask --wait delete DEMO-KB-012 question.md`, which prints:

    DEMO-KB-012 asks 'Delete the old log files?'
    The user is away, but this waits, as
    it asks about a delete.

That worker leaves the files alone and goes on with its other work.

At 07:15 the user is back, and the hub runs `hub back`:

    1 pick went ahead without you.

    **P1. Which name for the new flag? (DEMO-KB-007, asked 2026-12-14)**
    Went ahead on A.
    Which name should the new flag get?
    - A. --dry-run
    - B. --preview
    Recommended: A, since other commands use it.
    If no reply: A.

    Reply like `P1B` to change one, or `P1A` to keep it.

The user replies `P1A`, and the hub records it with `hub answer P1 A`.
The delete question is still in the wait list, which `hub waiting`
prints, and the user answers it there.

## How it helps

The cost of a wrong pick is small and known. The user sees the pick
the next morning, and a different answer changes work that is at most
one night old. The cost of waiting was a night of no work on that
card, every time.

The kinds that wait keep the costly mistakes out. A merge, a delete or
a secret is not undone by a reply the next morning, so those questions
still stop for the user.

## Limits

- `hub back` and `hub picks` number at most nine picks, P1 to P9. A
  `Not shown:` line counts the rest, which get numbers once the first
  nine are answered.
- Whether a question must wait is the asker's call. A question about a
  costly step that is asked without `--wait` goes on as a pick.
- An approval tap still needs a person, whatever a pick says. A worker
  that goes on with a pick cannot open, edit or merge a pull request
  without that tap.
