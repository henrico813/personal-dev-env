# Every wait in the question screen

`/q` is regent's question screen. It now lists every kind of wait on
the wait list, one row each, and `hub` tells the phone about new
waits. This page explains what the feature is, why it exists, which outside
idea it follows and why `hub` needs it. For the notices, read
[hub full help](../reference/full-help.md#hub-watch).

## What it is

`/q` used to show only questions asked on cards. It now shows each
wait of the wait list, such as approvals and sessions that wait in
their tabs. The picked wait's text shows under the list. On a session
wait whose session still runs, `Enter` goes to its tab. On a flag
wait, `x` asks to end the wait, and `Yes` ends it.

`hub go NAME` shows a named session's tab. While the user is away,
`hub watch` reads the wait list once a minute. When waits are new, it
sends the phone one notice, titled `1 new wait` or `3 new waits`, with
the first five by name and text. It records each sent wait, so each is
sent once.

## Why it exists

The screen left out every wait that was not a card question, and the
user had to ask to learn that anything new waited.

## The idea it follows

The software factory idea the other pages follow has no phone screen
and sends no notices. This screen and its notices go past it.

## Why `hub` needs it

A program that works on its own must tell the user when it needs them,
once, and show what it asks. This screen and its notices do that, so the
user does not have to ask.
