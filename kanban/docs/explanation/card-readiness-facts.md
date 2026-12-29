# Card readiness facts

Card readiness facts are four fields that `card list --json`,
`card show --json` and `card board --json` add to every card. This page
explains what the feature is, why it exists, which outside idea it follows
and why `hub` needs it. For the exact fields, read the
[card reference](../reference/card.md).

## What it is

- `has_criteria` is true when the card has an Acceptance Criteria
  checkbox with words in it.
- `first_criterion` is the words of the first such checkbox.
- `depends_on` lists the keys of the cards that must be done first. It
  comes from an optional frontmatter field that
  `card set KEY --depends-on KEYS` writes. `card check` reports a key
  that names no card and a cycle of keys.
- `criteria_sha256` is a hash of the Context and Acceptance Criteria
  text. It changes when the words of either section change, and never
  when the Log changes.

`card` only stores and checks these facts. Whether a card is ready is
for the program that reads them.

## Why it exists

To learn whether a todo card could start, a reader had to run
`card show` once for each card and read its note. A board of a hundred
cards meant a hundred processes, and each reader had to know how to read
the sections of a note. The hash gives a reader a cheap way to see that
a card's task text changed since it last looked.

Putting the facts in the JSON that `card` already prints means one call
answers the question for every card, and no other program has to parse the Context or Acceptance Criteria
text to get these facts.

## The idea it follows

In some software factories, a task can wait for other tasks, and that
wait keeps the task from being ready. `depends_on` is the same idea:
the prerequisite that holds a card back.

The hash of a card's text has no match in that idea. Such a factory
works on one project, so it does not serve its facts to a separate
program.

## Why `hub` needs it

`hub` decides which cards are ready and whose turn each one is, on every
board read. Starting a card, queueing it and listing it all depend on
that answer. These facts let `hub` get it in one call, and let `card` alone read those sections.
