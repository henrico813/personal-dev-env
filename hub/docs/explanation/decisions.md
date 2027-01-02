# Decisions: keep the questions, picks, rules and approval requests the user decides

The decisions capability keeps what waits on the user and what the
user decided. It holds each
[open question](../reference/dictionary.md#decisions), builds the wait
list, records answers and picks, and changes a rule only after the
user approves. This page explains how its parts work together and
where its code is. For what each command prints, read
[hub full help](../reference/full-help.md).

## What it does

It asks. `hub ask` puts a question for the user on its card, or saves
it as a session wait when no card can hold it. A session wait is a
flag or a question kept in `hub/session-waits.json` in the state
folder, outside any card. While the user is away,
it files the question as a pick when its `Recommended:` line names one
choice. `hub ask --wait` keeps a question waiting instead, such as one
about a merge or a delete, and saves the reason in a `Held:` line.

It lists every wait. `hub waiting` prints the wait list, which holds
everything that waits on the user, each wait once.

It briefs the user. `hub brief` prints the board line, each pending
approval request, `reviews.md` and each open question in full. Cards
that wait on people outside the team come last. It does not read the
wait list.

It records the user's reply. `hub answer` records an answer under the
question's number. A pick is a question whose work goes on with its
recommended choice until the user answers, and `hub picks` lists and
changes picks.

It keeps the user's rules. `hub rules` prints the rules of `rules.md`
that still hold. Its `add`, `change` and `end` steps ask the user
before a rule changes, and `hub approval` checks the change and writes
it after the user's yes.

It reads approval requests. `hub requests` reads each approval request
file fresh, so the hub can tell an approval that waits from one that
does not.

## How the parts work together

Follow one question. `commands/decisions/ask.rs` calls
`decisions/asking.rs`, which checks that the question file has its
parts and adds the question as one item under Open Questions on the
card. `card` numbers and dates the item. `decisions/questions.rs`
reads those items back from every card in a listed stage.

`hub waiting` then builds the wait list. `list_waits` in
`decisions/waits.rs` gathers the open questions, the approval
requests, the sessions that wait in their tabs, the faults and the
cards whose next step is the user's. Faults come first, then
approvals, then any wait older than a day, then the rest by kind.
`decisions/question_numbers.rs` gives each new question a number from
Q1 to Q9 and saves it in the state folder, so every hub on the PC
shows the same number. `decisions/waiting_list.rs` prints the list and
puts its length on the front hub's sidebar row.

The user replies with a number and a choice, such as `Q3A`.
`commands/decisions/answer.rs` finds the question by its number and
records the reply on the card that holds it. For a question no card
holds, it ends the session wait.

A change to a rule goes through the user too. `hub rules add` calls
`run_rule_change` in `decisions/rules/change.rs`. It stores one ask
about the change in `rules-waiting.json` in the run folder and hands
it to the `request` program in `pdev/`, which puts the question to
the user.
`request` starts `hub approval prepare` to check the change and build
what the user reads, and `hub approval run` to write the change after
the user's yes. Both are in `decisions/rules/approval_adapter.rs`.
Only a rule the user approved is live, except that unapproved rules
stay live through the date in `rules-adopt-pending`.

Other capabilities read the wait list. The [board](board.md) prints it
on its first screen, and the [watch](watch.md) sends the phone one
notice that names the new waits. `hub waiting` reads
[presence](presence.md) to put the word `away` beside the count on the
front hub's sidebar row.

The marks follow the wait list too. `sync_marks` in
`decisions/waits.rs` sets and clears each worker's mark from it. A
command that saves or ends a session wait runs it, such as `hub flag`
and `hub unflag` of [layout](layout.md), and `hub watch` runs it each
minute.

## Where it lives in the code

The capability folder is `hub/src/decisions/`.

| Command | Command file | Work file |
| --- | --- | --- |
| `hub ask` | `hub/src/commands/decisions/ask.rs` | `decisions/asking.rs` |
| `hub answer` | `hub/src/commands/decisions/answer.rs` | `decisions/asking.rs` |
| `hub waiting` | `hub/src/commands/decisions/waiting.rs` | `decisions/waiting_list.rs` |
| `hub brief` | `hub/src/commands/decisions/brief.rs` | `decisions/briefing.rs` |
| `hub picks` | `hub/src/commands/decisions/picks.rs` | `decisions/pick_list.rs` |
| `hub rules` | `hub/src/commands/decisions/rules.rs` | `decisions/rules/` |
| `hub approval` | `hub/src/commands/decisions/approval.rs` | `decisions/rules/approval_adapter.rs` |
| `hub requests` | `hub/src/commands/decisions/requests.rs` | `decisions/request_files.rs` |

`decisions/waits.rs` holds the wait list that the commands above and
the board share, and `sync_marks`, which sets and clears the marks.
The tests are in `hub/tests/hub/commands/decisions/`
and `hub/tests/hub/decisions/`.

## What it saves

- Open questions and picks, as items on their cards. `card` writes
  them; `hub` never edits a card file itself.
- `hub/session-waits.json` in the state folder, which holds each
  session wait: a flag with its reason, or a question no card holds.
- `hub/session-waits-log.jsonl` in the state folder, the wait log. It
  gets one line each time a session wait is saved, replaced, unflagged,
  answered or dropped, and it only grows.
- `questions.json` and `picks.json` in the state folder, the question
  and pick numbers every hub on the PC shares.
- `rules.md` in the run folder, with `rules-archive.md` for ended
  rules, `rules-approved.json` for the rules the user approved and
  `rules-waiting.json` for the asks that wait on the user.

## Related pages

- [hub dictionary](../reference/dictionary.md#decisions), for wait
  list, open question, question number, pick, rule and approval
  request.
- [The wait list and the marks](wait-list.md), for why one list holds
  every wait.
- [The question list and wait notices](question-screen.md), for how the
  phone answers each question.
- [Away mode](away-mode.md), for the picks filed while the user is
  away and the questions that still wait.
- [Presence](presence.md), which says whether the user is away.
- [Layout](layout.md), whose `hub flag` and `hub unflag` save and end
  a flag wait.
- [hub full help](../reference/full-help.md), for each command's output.
