# Saved waits

A saved wait is a record of something that waits on the user, kept with
the text of what it asks. `hub` writes it to
`~/.local/state/pde/hub/session-waits.json`, one file for the PC, and
logs each change in `session-waits-log.jsonl` beside it. This page
explains what the feature is, why it exists, which outside idea it follows
and why `hub` needs it. For the flags and exit codes, read
[hub commands](../reference/commands.md).

## What it is

A session can wait on the user in two ways:

- It is flagged: `hub flag` marks its tab. The command now refuses
  without `--why "<one line>"`, and the reason is saved with the mark.
- It asks a question that fits no card. A card is a task note that can
  hold a question. `hub ask --session <name> <file>` saves the whole
  question instead of leaving it in chat.

`hub waiting` prints every saved wait with its text, from any session on
the PC. `hub answer --wait <id>` records an answer and ends the wait.
`hub unflag <name> --why "<reason>"` ends a flag, and never a question.

The session that waits may run these commands for itself, so a worker
files its own question and no hub has to pass it on.

A saved wait is never removed because its tab closed. It stays in the
list and is marked `session gone`, until someone answers it, drops it
with a reason or unflags it.

## Why it exists

Before this change, a wait in a tab was only a mark. The code that finds
it returned the word `blocked` or `needs you` and no text, so no list
could say what was asked. A flag set on an idle or finished session
stayed until a hub typed `hub unflag` or handed the session off, and
when the hub handed off, the reason for the flag was lost.

A question that fits no card had no place to live. `hub ask` saved a
question only on a card in a listed stage, so the `herdr-hub` skill told
a hub to ask the rest in its own message. No command read that message.
A restart or a handoff to a new hub session lost it, and the user had to
open each tab to learn what it asked.

This showed on one day. The question screen listed 2 questions while 12
tabs carried the "needs you" mark. Five of the marks were stale, since
their sessions had finished and asked nothing. Seven held real questions
that had been asked only in a hub's own chat or left in a worker's pane.
Nothing told the user which was which.

Saving the text fixes both halves. A stale mark can be ended with a
reason, and a real question is kept until someone answers it, even
after the hub session that passed it on is gone.

## The idea it follows

Some software factories keep a task's question as a saved record, and
"answer" is one of the fixed steps for the owner. A saved wait follows
the same idea. The question is stored, it is shown to the user with its
text, and the user's answer is a recorded step that ends it.

Flagging a session and keeping a wait for a session that is gone have
no match in that idea, which has no tabs or marks. Such a factory also
works on one project from one clone, so it never has many sessions on
one PC asking questions at once.

## Why `hub` needs it

A factory that works without the user watching must still stop for the
user in a way the user can see. A saved wait is that stop. It gives each
thing that waits on the user a place to live, with text, that outlives
the session that raised it.

This change is the first of a larger rework of `hub`. It needs nothing
else, so it comes first. The work after it builds on it:

- One ordered list of everything that waits on the user, which merges
  card questions, approvals, blocked panes and saved waits. Its length
  becomes the sidebar count, so the count cannot differ from what is
  listed.
- A question screen in the chat extension that goes through every kind
  of wait, one per screen, and phone notices that name each new wait
  once.
- Wakeups and a pickup queue that start work on their own. They depend
  on a wait being a stop the user can see and answer.
