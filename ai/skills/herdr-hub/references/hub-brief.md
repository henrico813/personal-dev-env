# What hub brief and hub waiting print, and hub ask takes

Read this when you run `hub brief` to bring the user what waits on them,
when you end a message with `hub waiting`, when you run `hub typed` to
look for answers before you list a question, when your prompt says your
screen shows the questions, or when you write a question for `hub ask`.

## Contents

- What `hub brief` prints, and `hub typed`: right below.
- [End each message with hub
  waiting](#end-each-message-with-hub-waiting)
- [A screen that shows the
  questions](#a-screen-that-shows-the-questions)
- [A question file](#a-question-file)
- [What hub ask refuses](#what-hub-ask-refuses)

`hub brief`'s first line is
`board active A of 16, in-review R of 12; K questions`.
When cards are blocked, a `blocked W, oldest D days`
line follows. Then it prints one line per approval request of any
tool that waits on the user, read fresh from the request files, with
its reference, time before it expires, and what it changes,
such as `approval A0016cd 1h12m left merge #515, demo/app`.
It leaves out a request in state `needs a newer hub` or
`unknown version`. A line such as `requests: 2 files need a newer hub`
counts the first kind changed in the last four hours. Tell the user
to update `hub`.
`hub requests` lists the same reference. Then come
`reviews.md` and every open question of each todo, active,
in-review or blocked card, each starting
`Question KEY Q3, asked DATE: TITLE`, and last the "Blocked (no
action needed)" list, with each card's days in the stage, title and
reason. That list is news for the user, such as for a standup, never
a question, so do not repeat it in other messages unless the user
asks.

When `card` cannot list the questions, the first line ends
`questions unread` and a `questions: REASON` section says why. Tell
the user that questions may wait, and fix the reason or run it
again.

A `Check first: the user wrote in NAME TIME` line under a question's
title names a session on its card where the user typed on or after
the day the question was asked. Read that session's pane before you
run `hub waiting`. When the user answered there, run `hub answer`
with that answer, so `hub waiting` leaves the question out. Never
show the line to the user.

The user may also have answered in another hub's chat, which is on no
card. `hub typed` prints what the user typed in every top-level session
on this PC, one line each, and leaves out subagent sessions. Run it once
before each message whose `hub waiting` output lists a question, from
the last run's time, so each run reads only what is new. A week of its
output can run past a thousand lines, so never read it whole:

- Find the time to pass. When `notes.md` in your run folder has no
  `hub typed run` line, even after a handoff, pass the oldest
  `asked DATE` that `hub brief` prints, since `hub waiting` leaves out
  its `Held:` questions. Otherwise pass the time on the newest
  `hub typed run` line. `--since` takes a date, such as `2026-12-16`, or
  a date and time, such as `2026-12-16 09:40`.
- Right before each run, note its time with
  `hub note --run "<run folder>" "hub typed run <time>"`, in the form
  `date '+%F %H:%M'` prints. A message the user types during the run is
  then in the next run.
- Write the output to a file in your run folder, as in
  `hub typed --since "<time>" > "<run folder>/typed.txt"`. Each run
  overwrites the file, and it stays in the run folder.
- Search that file with `rg` for each waiting question's card key and
  words from its title, and read only the lines that match.
- An undated question is one typed into a card's Open Questions by hand,
  not added with `hub ask`, so `hub brief` shows it as `undated`. It has
  no date to check from, so it gets only the other checks SKILL.md
  lists. When only undated questions wait, skip `hub typed`.

Of the lines `hub typed` prints, a plain reply settles a question only
in your own chat or one of the card's sessions; a line from any other
session settles it only when it names the card key or what the question
asks about. The card's sessions are the ones SKILL.md's "Questions for
the user" lists among the places to check. Record that answer with
`hub answer` by card key and card number, then `hub send` it to the
card's session, as SKILL.md says for a reply key.

In a line such as `DEMO-516 Q2 A`, `Q2` is the card's own question
number, since a card key comes before it. A `Q` number with no card key
before it settles nothing. Nor does a bare or short reply from another
session, such as `Q2A`, `q1a`, `yes`, `proceed` or "any order", so the
question stays listed. The hub or session in that chat records its own
answers, and a bare key there may use that chat's own numbers. A bare
key may also name an older question, since numbers start again at Q1, as
[End each message with hub waiting](#end-each-message-with-hub-waiting)
says.

Show `reviews.md` as printed. Leave the questions out of your own
text, since the `hub waiting` output that ends each message shows
them. A hub whose screen shows the questions leaves the card
questions out too, and names one only when its message needs to. It
states each session question and flag wait, as
[A screen that shows the questions](#a-screen-that-shows-the-questions)
says.

When you release a draft, as SKILL.md's Cards section allows, record it
with a `hub note` line that starts `released KEY`. `hub brief` does not
list them. After `hub brief`'s own parts, add a "Released by the hub"
list. It covers the `released` lines in `notes.md` after the last
`brief shown` line, or all of them when there is no `brief shown` line
yet. Each list line holds the card's key and its current title and
stage. Take the title and stage from `card show KEY`. Leave the list out
when it would be empty. It is news for the user, not a question. Then
add a `hub note` line `brief shown`.

## End each message with hub waiting

SKILL.md's "Questions for the user" says when to run
`hub waiting --run "<run folder>"` and that its output ends every
message, word for word, unless your prompt says your screen shows the
questions.

- It prints each question whole, oldest first, with its card key and
  its question number, such as `Q2`. Every hub on this PC shows the
  same number for a question. Numbers start again at Q1 only once
  every numbered question is answered or dropped. Past Q9, one
  `Held:` line counts the rest, which get numbers once Q1 to Q9 are
  answered. `hub brief`, `card show` and
  `card edit` show the card number instead, the number the card gave
  the question.
- A session question, one saved with `hub ask --session`, prints
  among them with its session's name where a card question has its
  card key, as in `**Q4. Deploy tonight? (docs-fix, asked DATE)**`.
  [session-waits.md](session-waits.md) says how to answer one.
- A flag wait prints as one line with the text
  `hub flag --why` saved and its age, such as
  `tab docs-fix: review the plan (go docs-fix, 3h)`, or ending
  `(session gone)` once its session is gone. One older than a day
  starts with `! `, as in
  `! tab docs-fix: review the plan (go docs-fix, 2d)`. Paste these
  lines too.
  Such a line tells the user what its session waits on, so add no
  sentence of your own that repeats it. For a `blocked` session, add
  only your recommendation, since its `tab` line already gives the
  rest of what SKILL.md's "Waiting on the user" asks for.
- Every other wait prints as one line too. A `blocked` session with
  no flag wait has a `tab` line with the newest line of its pane, or
  `blocked, waits for you in its tab` when that line cannot be read.
  That line has no age and does not end `(session gone)`, which
  tells it from a flag wait. A fault in the hub prints as a line
  that starts with `!` and has no kind word, as in
  `!   hub watcher stopped (hub watch start)`. The words in brackets
  are the command that fixes it. A wait older than a day keeps its
  kind word after the `! `. An
  approval starts with `apv`, a card whose next step is the user's
  with `card`, and a pull request to review with `rev`. Paste these
  lines too. A `tab` line with no flag wait adds to what you tell
  the user its session waits on, and does not replace it.
- The first line counts every wait by kind, such as
  `3 wait on you: 1 approval, 1 question, 1 tab.`, and reads
  `Nothing waits on you.` when none does. When a
  `Sessions could not be read:` line follows the list, paste it as
  it is.
- The echo line of `hub answer Q2` names the question it recorded,
  so show that line to the user.
- SKILL.md's "Questions for the user" says when `hub answer` takes a
  question number and when it takes the card key and card number.
- When `hub answer` says it added the answer but the question stays
  open, find its card number with `card show KEY`, since a hand edit
  can renumber a hand-typed item. Remove it with that number, as in
  `card edit DEMO-516 "Open Questions" Q4 --remove`; a bare `4` picks
  the fourth item instead. Never run `hub answer` for it again, since
  that adds a second answer.
- When `hub answer Q2` refuses the number, since no question holds it
  or its question changed, run `hub waiting` and ask which question
  the reply answers, as the last item here says.
- `hub waiting` also shows the count on your sidebar row, such as
  `hub free, 2 for you`. The count is the first line's number, so it
  covers every wait.
- Check your own text with the `status-updates` checker before you
  add the output, since its form is not the checker's.
- Save a question about a reply, such as which question it answers,
  with `hub ask --session` under your own name, as SKILL.md's
  "Questions for the user" says. `hub waiting` then prints it with
  a number, like every other question.

## A screen that shows the questions

A hub can run in a program that shows the waiting questions itself.
A hub in Pi (an agent program) with its regent extension does: regent
draws a strip of the board above the chat, its `/q` screen steps
through every wait, its `/qq` list answers a question, and its `/qg`
screen shows `hub groom`'s suggested cards and rewrites. Its system
prompt then says its screen shows all that waits on the user. Pasting
`hub waiting` output there repeats the screen, so:

- Still run `hub waiting --run "<run folder>"` right before each
  message, even if you ran it a turn ago, since it sets the count on
  your sidebar row. Do not paste its output, the `tab` lines
  included, since the strip's wait count includes those sessions
  and regent's `/board` names each one.
- Leave the questions out of your text. When a message to the user
  needs one, name it by its quoted title and its card key or
  session's name, such as "'Tent size: two people or four?' on
  DEMO-77". Never use a `Q` number, the card's own or the one
  `hub waiting` gave: the answer screens show neither, and only
  `/board` shows the second.
- `/q` shows each wait that `hub waiting` lists, one per screen. A
  card or session question shows with its choices, and a flag wait
  with its saved text. The `apv`, `card`, `rev`, `ref`, `tab` and
  fault lines each get a screen too. Leave all of them out of your text.
- On a flag wait, the user can press `x` in `/q`. The screen then
  ends the wait with `hub unflag`, with the reason
  `ended by the user`, and sends your chat no message. Do not run
  `hub unflag` for it, and relay nothing.
- When the user answers a session question in your chat, record it
  with `hub answer --wait <id> "<answer>"`, never by a `Q` number,
  and do not show its echo line. Find the ID by the question's
  session and title with the `jq` command in
  [session-waits.md](session-waits.md)'s "Answer or end a session
  question". Then send the answer to the session that asked, except
  in the two cases that section names.
- The user may answer in your chat, such as `B` after you named one
  question. Record it with `hub answer` by card key and card number,
  such as `hub answer DEMO-77 Q4 "B"`, as SKILL.md's "Questions for
  the user" says. Find the card number with `card show KEY`. Do not
  show its echo line, since it may hold a `Q` number; name the
  question by its title instead. Then `hub send` the answer to the
  card's worker.
- An answer screen runs `hub answer` itself. It then sends your chat
  a message that starts "The user answered a card question", with
  `Card:`, `Question:` and `Answer:` lines. For a session question it
  starts "The user answered a session question", with `Session:`,
  `Wait:`, `Question:` and `Answer:` lines. The `Wait:` line holds
  the wait's ID, such as `sq:7`. A `Note:` line follows when the
  save may have gone wrong. Never run `hub answer` for that message,
  since the answer is already saved. On a card question, a second run
  adds a second answer.
- Relay a card answer message with no `Note:` line: `hub send` the
  card's worker a message that quotes the question's title and the
  answer. Send it with `--file`, as SKILL.md's "Send to a session"
  says for a message that holds quotes:

      hub send --run "<run folder>" <worker> --file <path>

  The card's worker is the session named after the card key, such as
  `demo-77-build`, which `hub status` lists even when it is parked.
  Send to it even then, as SKILL.md's "Questions for the user" says.
  When it lists no worker for the card, send nothing; its next worker
  reads the answer on the card. In an auto run, send it to the hub of
  the auto run instead, as the `auto-run` skill says.
- Relay a session answer message with no `Note:` line to the session
  its `Session:` line names, with `--file` as above. Send nothing
  when you or the hub before you asked the question, or when that
  session is gone. [session-waits.md](session-waits.md)'s "Answer or
  end a session question" owns these rules.
- Check a message with a `Note:` line before you relay it. A `Note:`
  line that contains:
  - `hub answer timed out`: on a card answer, read `card show KEY`,
    and relay the answer only when the card shows it. On a session
    answer, run `hub waiting --run "<run folder>"` and look for the
    question by its title and session, since `hub waiting` prints
    the `Wait:` ID only for a held question. Relay the answer only
    when it is no longer listed. Otherwise tell the user the answer
    is missing.
  - `saved on a different question`: relay nothing. Tell the user the
    answer went to the question the note names, and quote both
    titles.
  - `still shows it open`: relay the answer, then remove the question
    with `card edit`, as "End each message with hub waiting" says for
    an answer that stays open.
- A hub whose prompt does not say its screen shows all that waits on
  the user pastes `hub waiting` output as SKILL.md says, even in Pi.

## A question file

A `hub ask <key> <question file>` file looks like this:

    ## New model overnight

    Deploy the new model tonight so you can test it in the morning?

    - A. Deploy from the branch, with the undo path ready.
    - B. Wait until you return.

    Recommended: A, since you want to test it in the morning.
    If no reply: nothing deploys; the worker goes on with its tests.
    Depends on: your rule of 2026-11-09 to test it in the morning.

The `If no reply:` line says what stays blocked and what the worker
does meanwhile. While the user is away, this question becomes a
pick, so the work goes on with A instead, as away.md says. Add
`Depends on:` when the question rests on an earlier decision, and
name who made it.

## What hub ask refuses

`hub ask` refuses a question with a part missing. Every part of the
file above is needed except `Depends on:`: the `## ` title, the
question, two or more `- ` choices, `Recommended:` and
`If no reply:`. It also refuses a card in the draft, done or dropped
stage, since the hub lists questions only on todo, active, in-review
and blocked cards. A draft is the user's backlog, so after that
refusal a note on the draft's work goes to the draft's Context with
`card add`. A question the user must answer is saved with
`hub ask --session`. SKILL.md's "Questions for the user" says both.
It refuses a question whose
title an open question on the card already has. A card can hold
several open questions, each with its own card number. While a card
has one, `hub status` shows the card's sessions as `flagged`.
