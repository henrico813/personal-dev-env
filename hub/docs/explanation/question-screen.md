# The question list and wait notices

`/q` is regent's question list. It lists every question that waits on
the user, from cards and from sessions, and `hub` tells the phone about
new waits. This page explains what the feature is, why it exists, which
outside idea it follows and why `hub` needs it. For the notices, read
[hub full help](../reference/full-help.md#hub-watch).

## What it is

`/q` lists the card questions, then the questions sessions asked with
`hub ask --session`. Each row shows the card key or the session's name,
then the question's title. `/` searches the list. Enter opens a
question. The user picks a choice or types an answer, and Yes saves it
with `hub answer`, or `hub answer --wait` for a session question. The
list then shows again with the questions that still wait.

Other waits get no screen in `/q`. `/qa` lists approval requests, and
`/board` lists every wait, such as sessions that wait in their tabs.
`hub go NAME` shows a named session's tab.

While the user is away, `hub watch` reads the wait list once a minute.
When waits are new, it sends the phone one notice, titled `1 new wait`
or `3 new waits`, with the first five by name and text. It records each
sent wait, so each is sent once.

## Why it exists

Regent had two commands for waiting questions, `/q` with one wait per
screen and `/qq` with a list, and the user had to remember which one to
open. The list stayed, under the shorter name. Without notices, the
user had to ask to learn that anything new waited.

## The idea it follows

The software factory idea the other pages follow has no phone screen
and sends no notices. This list and its notices go past it.

## Why `hub` needs it

A program that works on its own must tell the user when it needs them,
once, and show what it asks. This list and its notices do that, so the
user does not have to ask.
