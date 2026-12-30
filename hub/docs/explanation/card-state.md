# Card state and next step

Card state is what `hub` works out about a card on each board read:
whether the card is ready, what its next step is, and whether that step
is the user's. This page explains what the feature is, why it exists,
which outside idea it follows and why `hub` needs it. For the JSON fields,
read [hub commands](../reference/commands.md).

## What it is

`derive_card_state` in `hub/src/board/card_state.rs` takes the facts the
board read already holds and returns four things:

- `readiness`: `ready`, `waiting_on`, `needs_criteria`, `in_progress`,
  `in_review` or `blocked_external`.
- `next`: one fixed next step, such as `answer_question`, `review_pr`,
  `start_worker` or `add_criteria`.
- `needs_owner`: true when the next step is the user's.
- `work_summary`: a worker's status line, else a todo card's first
  criterion.

The first rule that matches decides the step. A pending approval
request comes first, then an open question, then a stall, such as a
worker that waits in its tab. Only then do the rules for the card's
stage apply. The function reads no file and no clock.

One fact is how the card's branch stands against the repository's
default branch, which the board read takes from git for an active or
in-review card with a running worker on this PC. A conflict that no
rebase can settle, such as a binary file changed on both sides, gives
`resolve_conflict` before every other step of the stage, and that
step is the user's. An in-review card whose branch conflicts in text
with the default branch gives `rebase_pr`, after `fix_ci` and before
`wait_worker`. The herdr-hub skill's `hub-next-lines.md` says what
the hub has the worker do. A branch that is only behind can still be
reviewed, so it keeps the usual steps, and `review_pr` adds `behind`
to its detail, such as `PR #7, behind`.

`hub board --json` carries the state of each card and the pending
approvals. A card's details page prints its `next` step.

## Why it exists

The next step used to come from a `next:` line that a session wrote by
hand into the card's Log section, its dated note lines. Each program that wanted the step parsed that
line itself.

Working the state out from facts makes the hand-written line a detail
only. The hub uses it to name a pull request for `review_pr` when the
read found no open one. Every hub view now asks the same function.
Regent still parses the `next:` line on its own.

## The idea it follows

Some software factories keep one card type and one function that
suggests each card's next step, and every view calls that function.
A flag on the step separates the owner's steps from the agent's.
`derive_card_state` follows that idea.

The idea has no part for many projects. `hub` reads cards from many
projects and sessions, so its rules also look at pending approvals
and at sessions that wait in their tabs.

## Why `hub` needs it

Everything that acts on a card needs to know whether it is ready and
whose turn it is. Starting a worker, waking one and ordering a queue
should ask one function rather than each keep its own rules. A factory
that runs on its own also needs to know which cards wait for the user,
and this is where that is decided.
