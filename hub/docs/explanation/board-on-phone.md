# The board on the phone

The board strip and `/board` show the whole pipeline in regent without
starting a process. This page explains what the feature is, why it
exists, which outside idea it follows and why `hub` needs it. For the board
JSON, read [hub commands](../reference/commands.md#board).

## What it is

`/board` prints four blocks from the board reply regent already holds:
NEEDS YOU, ACTIVE, IN REVIEW and QUEUE. QUEUE lists the queued cards
first, as `q1`, `q2` in queue order, then the first ready cards. A
last line counts any cards it leaves out. The
strip above the input shows a count of ready cards. Its second row shows the newest
wait's text, unless a failed read or a problem line takes that row.

## Why it exists

On a 40-column phone screen, the state of all work should show in a
second, without a command that starts a process.

## The idea it follows

Some software factories draw every view of their tasks from one
derived state. The same holds here: the strip and `/board` draw from
one saved board read, so they cannot differ.

The phone screen has no match in that idea.

## Why `hub` needs it

A user who lets work run alone must be able to check the whole pipeline
at a glance. This is that check.
