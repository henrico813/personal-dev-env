# Tick a card's criteria

A worker on a card reads this when it starts the card's work, and an
auto run's worker before its last report. A hub reads it when a pull
request merges, and before it ticks a box itself.

When a pull request merges, `pde-gh-write` runs `card merged <URL>`.
That command moves each card that links the pull request to `done`
once every Acceptance Criteria box is ticked. It leaves a card with an
unticked box in its stage, so the user would have to close it by hand.

The session that checked a criterion ticks its box and notes its
evidence, as soon as it has checked it:

    card edit KEY "Acceptance Criteria" N --tick --by <your name>
    card note KEY "criterion N: <evidence>" --by <your name>

- KEY is the card's key, such as `ABC-12`. N is the criterion's
  number, which `card show KEY --section "Acceptance Criteria"`
  prints. Your name is your Herdr agent name.
- A tick changes no criterion's text, so it needs no yes from the
  user.
- The evidence is what was run or read, such as a test's name or a
  line of a pull request's Testing section.
- Never tick a criterion that only the user can check, such as how a
  screen looks to them. Name it in your report instead, so the hub
  can ask the user.
- A worker names each criterion it left unticked in its last report,
  with why.
- A worker links its pull request to its card with
  `card link KEY <URL>` once the pull request is open. `card merged`
  finds a card only through that link.
- A hub ticks a box only from evidence it read itself: a worker's
  report, the card's `criterion N:` notes, or the merged pull request.
  A box ticked on a guess closes a card whose work nobody checked.
- When a merged pull request was never linked, the hub links it with
  `card link KEY <URL>`, then runs `card merged <URL>` itself.
