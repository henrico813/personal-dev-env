# The queue page of the board

The queue page is page 6 of `hub board`. It lists the cards that wait to
be started. This page explains what the feature is, why it exists, which
outside idea it follows and why `hub` needs it. For the keys and element
ids, read [hub full help](../reference/full-help.md).

## What it is

Page 6, QUEUE, lists the todo and draft cards in four groups:

- READY: todo cards that can start.
- WAITING ON DEP: todo cards held back by a card in `depends_on`, each
  with the key it waits on.
- REFINEMENTS: draft cards with a waiting proposal, a rewrite that
  `hub groom` suggested. Each row starts with `you`, since only the
  user decides a proposal, in `/qg`. The group shows only while it
  holds a card.
- DRAFT: todo cards with no acceptance criteria, then the other draft
  cards. This group starts folded.

A suggested new card has no card yet, so it is on no page. It waits
in `hub waiting` and `/qg`.

A row starts with `you` when the card's next step is the user's. Two
keys change the view. `f` shows one project at a time. `o` switches the
sort between `in-progress first` and `needs-you first`. The first
screen's QUEUE block shows only a count, such as `118 todo · 12 ready`.

## Why it exists

Page 3 held every card in work and the todo cards too, so work in flight
and work not yet started were mixed. Once cards carry readiness, the
board can show what could start next, apart from what is running.

## The idea it follows

Some software factories sort their task list in two orders: work in
progress first, or the owner's tasks first. The `o` key gives the
same two orders.

The project filter has no match in that idea. Such a factory works on
one project, so it has nothing to filter.

## Why `hub` needs it

Before `hub` starts cards by itself, the user must be able to see what it
would start next. The queue page shows it, with the reason each card is
held back. When a pickup queue exists later, this page is where its
choices are visible first.
