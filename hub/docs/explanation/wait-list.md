# The wait list and the marks

The wait list is one ordered list of everything that waits on the user.
`hub` also keeps each worker's "needs you" mark in step with it. This
page explains what the feature is, why it exists, which outside idea it
follows and why `hub` needs it. For the output, read
[hub full help](../reference/full-help.md#hub-waiting).

## What it is

`hub waiting` and `hub board --json` print the same list, which holds:

- faults, such as a stopped watcher, a hub that stopped listening to
  its workers' reports, tabs left open by runs whose hub ended, or a
  card's wakeup that no running hub can take,
- approvals,
- sessions that wait in their tabs,
- questions, including saved session questions,
- proposals, the card rewrites and new cards that `hub groom`
  suggested,
- cards whose next step is the user's, and pull requests to review.

Faults come first, then approvals, then any wait older than a day. The
rest follow by kind. The length of the list is the number on the hub's
row in the sidebar.

Proposals come after the questions and the sessions, and before the
cards. A proposal keeps no time, so it shows no age and never moves
up among the old waits. `hub waiting` folds them into one row, such
as `ref 3 proposals /qg`, so five proposals still take one line of a
phone. `/qg` then shows them one per screen. The JSON lists each
one, since `/q` gives each wait its own screen.

Once a minute, `hub watch` sets each worker's mark from the list. A
worker that is blocked or has a saved wait is marked. Every other mark is
cleared. The first pass on a PC saves a wait for each mark set by hand,
so no old mark is cleared without a record.

## Why it exists

The sidebar count came from card questions only, so it could read
lower than the "needs you" marks on tabs, and a mark could stay after
its cause was gone.

One list with one count means the number and the list cannot differ.
Marks follow the list, so a mark with nothing behind it goes away.

## The idea it follows

Some software factories sort every task that waits on the owner to
the top of one list, from one derived flag. The wait list does the
same across sessions and cards.

The marks have no match in that idea, which has no tabs.

## Why `hub` needs it

A factory that runs alone must still stop for the user in a way the user
can see. This list is that stop, and its count is the sidebar's, so no
stale mark can hide a real wait or claim a false one.
