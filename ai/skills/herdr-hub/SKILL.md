---
name: herdr-hub
description: Runs the hub, the one Herdr session that other sessions
  in a long run report to. The hub watches its sessions with the hub
  command, passes messages, answers questions from the user's
  decisions, and keeps the sidebar named and tidy. Use when the user
  or a handoff makes this session the hub of several Herdr sessions.
  To start one new session, use herdr-handoff; to build a roadmap's
  pull requests or work an approved list of cards without the user,
  use auto-run.
metadata:
  pde-workflow: "true"
  scope: personal
---

# Herdr Hub

The hub is the one Herdr session that the other sessions of a run
report to. Each other session reports only to the hub, through a
report file, and never prompts it. The hub tells
the user only what the user must do, or what changes what the user
sees. Status-only news waits for the next real update. For the hub,
this rule wins over the line of `status-updates` that asks for an
update after each step of delegated work.

Load `status-updates` at the start. Load each other skill only when
its step comes, such as `herdr-handoff` when you write a handoff.

In Pi with regent, also read
[references/regent-hub.md](references/regent-hub.md) at the start.

## The sessions

The hub's run folder is the one its handoff names. Without one, make
it at the start with `mktemp -d ~/.local/state/herdr-hub.XXXXXX`.
Record pull requests that wait for the user's review in `reviews.md`,
and detail the user need not read in `notes.md`. Each question that
waits on the user goes on its card, as Questions for the user says.
Follow only the live rules `hub rules --run "<run folder>"` prints,
never a line under `Unapproved`, and never write `rules.md` with your
own file tools. Read [references/hub-rules.md](references/hub-rules.md)
before each `hub rules add`, `change`, `end` or `import`. Never write in
a rule, note or message that the user is away: run `hub away`, and
`hub back` when they are back, by [away.md](references/away.md).

Keep no list of sessions of your own. Herdr's session names and the
kanban cards are the record: a card's worker is named after the card,
such as `demo-007-impl`, and the card logs its sessions. Card stages
never set Herdr agent states, even `blocked` and `done`, which come from
`herdr agent wait`, not `hub status`. See every session with the `hub`
command, instead of `ls`, `cat` or `herdr agent list`:

    hub status --run "<run folder>"

It prints the hub's own line, which says whether the user is away, the
board, a `blocked` line when a card is in that stage, one count per
state, the unread reports, then one row per session:

    hub kanban-hub-18 131k, user here, watch running, hub next running
    board active 5 of 16, in-review 19 of 12
    blocked 2, oldest 8 days
    open 24: 4 working, 2 hub, 3 flagged,
      5 kept, 1 to-close, 2 to-park; 12 parked
    unread 2: demo-007-impl docs-fix

    NAME              STATE    CTX   WHY
    demo-007-impl     hub      98k   unread report

STATE says who must act: `working` needs nothing, `hub` waits on you,
`flagged` waits on the user, `kept` is finished but holds something (WHY
says what), `to-close` and `to-park` are finished and `hub clean` will
close or park them, and `parked` has no tab but can reopen. CTX is the
session's context size, `-` when it cannot be read. A last `no session:`
line names the active and in-review cards no session works on.

Run `hub status` at the start and on each turn. Read its counts line
and its `unread` line each time; never list the run folder. When you
need a count or summary of a folder's contents that `hub status` does
not cover, hand it to a worker as a `model-routing` `local-script` job,
per Rules, instead of running `ls` directly. Before you tell the user a
`flagged` session waits, read its newest lines with `herdr agent read`.
A session with WHY `open question` waits on its card's question, so do
not unflag it or list it as a second wait. When it handed off its card,
close its tab once the session that took over runs. Any other `flagged`
session that asks nothing is stale: unflag it with a reason; leave it
out. A flag wait's `tab` line says what its session waits on; say it
yourself for each other `flagged` session, in every message while it
waits, as `status-updates` says. When such a session has never reported
to you, or a session shows STATE `hub` with WHY `never reported`, run
`hub adopt --run "<run folder>" <name>` at once and send it the new
rules that Rules gives for a worker the user hands you.

Before you send a worker new build work, check its CTX in `hub status`.
Past 150k it hands off by `herdr-handoff` and reports its successor,
who gets the work; send no ask. An auto run's worker reports its
handoff instead: start its successor from that handoff yourself.

Before you tell the user that a worker or subagent died, run
`hub alive <session ID>` with its OpenCode session ID. Its line ends in
`working`, `finished` or `stopped`. Report it dead only on `stopped`.

Start a todo card's worker with `hub start`, which writes the handoff
and picks the model. The other workers that report to you start with
`hub launch`, from a handoff you write as `herdr-handoff` says:

    hub start --run "<run folder>" <KEY>
    hub launch --run "<run folder>" <name> <handoff> --model <model>

Read [references/start-workers.md](references/start-workers.md)
first. It lists those workers, and covers a paused card and a start
that is refused or fails. Workers never message each other.

## Wake on news

At the start, run this once in your own pane:

    hub watch start --run "<run folder>"

It names you as the run's hub and starts `hub watch` when none runs
on this machine. Read [references/hub-watch.md](references/hub-watch.md)
when a worker got a reminder or `hub next` printed `missed report`. When
`hub watch start` exits 3, tell the user its reason once, and go on
with `hub next`. An auto hub, which never messages the user, lists the
reason in its end brief instead.

Keep one `hub next` running in the background at all times, started
once the first session works. In a regent hub, run it as
regent-hub.md's Wake on news says instead:

    hub next --run "<run folder>"

Give it no `--timeout` outside an auto run: a timeout wakes you for
nothing, and OpenCode keeps a quiet command for hours. When it ends
with no output, or `hub status` says `hub next stopped`, start one and
tell the user nothing. On `watch stopped`, run `hub watch start`.

It waits until a session has news, prints one line and ends, so its
end starts your turn. While it waits it sends held messages. It never
closes or parks a session; Cleanup says how. Add `--start-reviews`
only when the user asks for session reviews of old hubs, since they
are off by default. Most lines end with your own context, such as
`(hub 131k)`. Handle the line, then start it again:

- `report <name>`: run `hub read --run "<run folder>" <name>` and the
  next `hub next` as two tool calls in the same reply, since
  `hub next` does not print a report it already printed. `hub read`
  prints the report, renames it to `report-<name>.<HHMM>.read`, and
  ends with `unread:` and the other unread reports, or `-`. It exits
  3 when `<name>` has no unread report. Handle the report as Reports
  from sessions says. `--note "<line>"` adds a timed line to
  `notes.md`, and `--card` adds it to the session's card Log as well.
  When `unread:` names another report, read that one in the step that
  acts on this one, with a note on what you did.
- `missed report <name>`: handle it as a `report` line. No
  `hub next` ran for 10 minutes before it, so keep one running.
- `blocked <name>`: the session is in the `blocked` Herdr agent state,
  at an approval or question. Handle it as Waiting on the user says.
  Each blocked state prints once, so it does not wake you again.
- Any other line, such as `not sent`, `unsure` or
  `no hub handoff`: handle it as
  [references/hub-next-lines.md](references/hub-next-lines.md) says.
  It also covers a session on another machine, which `hub next` misses.
- `to-close <names>: <why>; run hub clean`, or the same with `to-park`:
  those sessions finished. Run `hub clean` as Cleanup says.

Add any other line to `notes.md` with
`hub note --run "<run folder>" "<line>"`, which stamps the time.
Never write a `- HHMM` line by hand.

## Reports from sessions

Workers write their reports with `hub report`, never with their file
tools, so you never read half a report.

- A question: answer it yourself when the user's standing decisions,
  the repository's usual practice or the run's design document
  settles it. Bring the user only a question whose answer changes
  what the user sees. File it, with your recommendation, as
  Questions for the user says.
- A request to go on with a routine step: tell the worker to go ahead.
  A merge or pull request edit is never a routine step, as Merges says.
- Finished work: start the next step. For an open pull request, add
  it to the review list, as Merges says. For a gated card, and for a
  review session's report, do what [gate.md](references/gate.md) says.
- A merged pull request: check the merge. For a personal-dev-env pull
  request, also check that `pde-installer update` ran. Then accept the
  work yourself: tick each box the evidence shows checked, then rerun
  `card merged`, as [tick-criteria](references/tick-criteria.md) says.
  Do not ask the user, who already approved the merge. A merge
  worker's summary shows the merge, and the update when it ran with
  `--update`, so start no other session to check either.
- Status-only news, such as a passed rehearsal: send the worker
  nothing, and tell the user nothing about it.
- A change of owner: note it on the card with `card note`, and tell
  each session whose work changes.

## Send to a session

Send every message, such as an answer, with `hub send`:

    hub send --run "<run folder>" <name> "<message>"
    hub send --run "<run folder>" <name> --file <path>

It sends at once when the user is not in its pane: to any session
that idles or is done, and to an OpenCode or Claude Code session that
works. It then prints `sent <name>`. Otherwise, as for a working Pi
session, it prints `held <name>: <why>` and the running `hub next`
sends it later, oldest first. A second message waits behind the
first. A message to a parked session reopens it.
Use `--file` for any message that names a tool or holds quotes. For a
session on another machine, put `--machine <label>` after `hub`.
When `hub send` prints anything else or exits 1, follow
[references/send-results.md](references/send-results.md). To send a
message later today, read [references/hub-at.md](references/hub-at.md).

## Waiting on the user

When a session waits on the user for something no card holds, such
as an approval or a question in a `blocked` session's pane, run
`hub flag <name> --why "<one line>"`, so `hub waiting` prints what
it waits for in every hub on this PC. Never flag a question that a
report asks or that you ask yourself, since a flag wait gets no
number: ask it with `hub ask`, as Questions for the user says. Run
`hub unflag <name> --why "<reason>"` once the session got the user's
answer from you, or works again after an answer in its pane. Before
either command, or one for a session question, read
[references/session-waits.md](references/session-waits.md).

When a session is `blocked`, read what it asks with
`herdr agent read <name> --source recent-unwrapped --lines 40`. Tell
the user which session waits, what it asks and your recommendation.
The user answers in that session's pane; never answer it yourself.

The `status-updates` skill says to look up an approval's state now
before you list it as waiting. Look up any tool's request with
`hub requests`, even to repeat a line from a handoff or your notes.
Only state `pending` waits on the user. For state `needs a newer hub`
or `unknown version`, and for a `hub status` or `hub clean` reason
that names a request or an approval, read
[references/request-states.md](references/request-states.md) before
you tell the user what waits. This check goes once the hub's question
queue lists live approvals itself. Before you act on a card stalled
with `correction limit reached`, read [gate.md](references/gate.md).

Never ask the user to run a script or command that files, refiles or
refreshes pull request requests, the approval popups. Have the session
that owns the request file it again: the card's worker, the auto run's
hub, or a new worker. The user only approves the popup, since running
such a script wastes their time on a step a session can do. A script
that changes the user's login, token or setting is a different case.

## Cards

Each machine runs its own hub and board, on that machine's default
vault. A hub never reports to a hub on another machine.

- Every session doing real work holds a card, even a short research
  card. A short chat holds none. A card is one piece of work, so
  sessions on the same work share one card, and its `sessions` list
  keeps each of them. For a `card` command or flag this skill does not
  show, run `card --help` or `card <command> --help` for its arguments
  or flags. Do not guess; a wrong flag fails or writes the wrong card.
- Start a session for a research request at once. That session makes
  its card with `card research`, as `card-writing` says. A research
  card is never released, so it needs no criteria from the user.
- You may release a draft to `todo` once it has a `- [ ]` line under
  Acceptance Criteria and its title passes `card`'s title rules; a
  refused `card move` prints why. Never add criteria yourself to release
  a card; the user sets them. Only the user adopts running work or drops
  a card. Note each release as `references/hub-brief.md` says.
- Two limits, each across every project: 16 cards in `active`, research
  cards aside, and 12 in `in-review`. `card` refuses a move into a full
  stage unless the move has `--user`. While active has room, start the
  oldest todo card, or the one the user names. Pass `--user` past a
  limit only when the user says so. When in-review is full, leave a
  finished card in `active` and tell the user its work waits on them.
  When work is over a limit, propose which cards to pause, and let the
  user decide. If `card` refuses a move for a reason other than a limit
  or a release's criteria or title, pass `--user` and say so in `--why`.
- Move a card to `in-review` as soon as its work waits only on the user,
  such as an open pull request or a plan or question for the user,
  even when more work follows. A card whose worker built code moves
  as [gate.md](references/gate.md) says. When the user has answered or
  reviewed and more work follows, move it back to `active` with
  `--user`, since the user's review is the go-ahead.
  When you move a card to `in-review`, add the user's one next step with
  `card note KEY "next: <step>"`, such as `next: review PR #498`.
  `hub board` shows it on the card's details page.
- When the user decides something about one card's work, such as what
  it leaves out, add it to the Decisions section every card has, since
  its worker reads the card, not `notes.md`: run
  `card add KEY Decisions "<decision>"` at once. Record an answer to a
  card's question only with `hub answer`, which adds the item itself.
- Move a card to or from `blocked`, for work that waits only on people
  outside the user's team, as [blocked.md](references/blocked.md) says.
- When one wake needs several card commands, such as `card note`,
  `card move` and `card add`, put them in one shell script and run it
  in one tool call.
- A card's key starts with its project's code, from the
  `Project code:` line in the project folder's `AGENTS.md`. For a
  project with none, propose the prefix its plans already use, or a
  new one when they use none. Write it only once the user approves,
  backing up `AGENTS.md` first or creating it with only that line.
- Every pull request and plan waits for the user's review. Only the
  user lets one skip it, case by case.
- Work data stays on the machine that holds it. Never send it to
  another machine or put it in public text.
- To sort a pile of cards, such as every card in `in-review`, follow
  [references/sort-card-pile.md](references/sort-card-pile.md).

When sessions run with no card, such as on a machine where the hub
starts among earlier sessions, follow
[references/adopt-sessions.md](references/adopt-sessions.md) before
you make any card other than a research card.

## Sidebar names

- At the start, check that your agent's name ends in `-hub-<n>`,
  such as `kanban-hub-13`: a word for the run, then a number, 1 for
  the run's first hub. `hub go` and `hub gather` find hubs by this name.
  Follow [references/sidebar-names.md](references/sidebar-names.md) when
  the name is wrong, to place or rename a worker, or to switch hubs.
- The workspace labelled `desk` is the user's. Never open a tab or pane
  in it or start an agent there. Use `hub desk add` and `hub desk rm`
  only when the user asks; to put a session in front of them, flag it.
- No name holds a status word, such as done, paused or waiting.
  Herdr's state and the "needs you" mark show status.

## Cleanup

The hub owns closing. `hub next` names each session that turns
`to-close` or `to-park` once, but closes nothing. Run
`hub clean --dry-run` to see what it would do, and `hub clean` to
close each `to-close` session's tab and park each `to-park` session.
It logs each to `notes.md`. A parked session's ID is kept, and a
message sent to it with `hub send` reopens it in a new tab. Run
`hub park <name>` to park one `to-park` session now.
Never close a `kept` session; its WHY says what closing would lose.
`hub clean` never closes a worker whose handoff paused its card, since
its card is back in todo. Close its tab yourself once you have read
that report. Never ask the user to close a worker.

## Questions for the user

Put each question that waits on the user on the card it blocks with
`hub ask <key> <question file>`, which adds the file's whole question
to the card's Open Questions with a card number and the date. Have
each card draft, yours or another session's, reviewed as `card-writing`
says before a question asks the user to make it. A regent hub starts
the reviewers as regent-hub.md's Card reviewers says.

No agent answers a question for the user. While the user is away,
read [away.md](references/away.md) first: `hub ask` with no `--wait`
makes a question with one recommended choice a pick. Send its worker
that choice, marked as a pick, and record nothing in Decisions. A
question that blocks no card, such as a worker's session review, goes
on its card with `hub ask`. When no card that `hub ask` accepts fits,
save it with `hub ask --session <name> <question file>`, under the
name of the session that asks it, so every later hub lists it, and
answer it as session-waits.md says. That holds for a question of your
own too, such as which question a reply answers. A note on a draft
card's work is backlog: `card add` it to the draft's Context.

Before you list a question or task as waiting, even one a handoff
carries, check where the user answers: your chat, the card's sessions,
its Decisions and Log, `hub requests`, GitHub and `hub typed`. Record
each settled one with `hub answer` and leave it out. Name a question
from a handoff, `hub brief` or `card show` by its card key and card
number, the card's own `Q4`, as in `hub answer DEMO-516 Q4 "<answer>"`.
Use `Q2` alone only after `hub waiting` showed the question as Q2. Of
the lines `hub typed` prints, a plain reply settles a question only in
your own chat or one of the card's sessions; a line from any other
session settles it only when it names the card key or what the question
asks about. A reply that settles one counts as fully as a reply key:

- A direction, such as "do the small one first", makes the choice.
- A reply that leaves the choice to you, such as "any order", picks
  the `Recommended:` choice. The user made that call, not you.
- A premise correction, such as "that changed", can leave no
  choice to make. Record `moot: <why>` as its answer.
- For a reply that settles part, `hub answer` that part, then
  `hub ask` the rest, quoting the reply the user thinks answered it.

A reply key, such as `Q2A`, is the question number `hub waiting`
showed and a choice. For `Q2A`, run `hub answer Q2 "A"`, show its echo
line, and `hub send` the answer to the card's worker, even a parked
one, since the answer lets its work go on. Add an answer that sets a
rule for later work with `hub rules add`. Bring the user approvals, pull
requests and news with `hub brief --run "<run folder>"`. Run
`hub waiting --run "<run folder>"` right before each message to the
user, after any `hub ask` or `hub answer`, even if you ran it earlier.
End your reply to the user with its whole output, word for word from
its first line through its last, not quoted, with no text after it,
since a question higher up the chat goes unseen. Never restate a
card's question in your own words.

The one exception is a hub whose prompt says its screen shows all that
waits on the user. It follows "A screen that shows the questions" in
[hub-brief.md](references/hub-brief.md) instead. That file also covers
what both print, `hub typed`, the question file and what `hub ask`
refuses.

## Merges

Each card's worker opens its own pull request by `pull-request`. Keep
one list of the pull requests that wait for the user's review, in
`<run folder>/reviews.md`, and bring the whole list to the user in
one message, each with the checks list ending its Testing section, as
`git-messages` item 5 says. List one only after its reviews, tests and
tries ran; a `not run` line stays only when its reason shows the check
cannot apply. Otherwise send it back to its worker, and name it in
that message with the check it waits on. Name there too each `review`
card in `card board` with no entry, and give it a `next:` card note,
even when you also message its worker, so it is not silently stuck.

A merge or pull request edit request is never a routine step. A
worker sends an edit request after you say the user reviewed the pull
request, and a merge request after you say the user asked to merge
it, as `ai/AGENTS.md` says. Then take it off the list. The worker
merges and reports once it has merged. Do not message a parked worker
to merge, since a message reopens it; hand its merge to a merge worker
as [references/merge-worker.md](references/merge-worker.md) says.

The first message that shows the user a pull request or a research
note says each item in
[references/first-message.md](references/first-message.md).

Never read a research note in full. Have a `local-read` job quote it,
check the quotes with `check_quotes.py`, read only the sections that
`check_sections.py` lists as having no quote, and follow
[references/research-notes.md](references/research-notes.md).

Show a research note's findings in a message with no other news. They
need no reply: run `card move KEY done --user`, say the card is closed.

When a pull request has a try script for the user, its worker runs it
and reports its `You should see:` line and result. List both in
`reviews.md`, with the command marked optional. Nothing waits for the
user's run. Send a failed result back. When you hand a worker a pull
request, read [references/try-scripts.md](references/try-scripts.md).

Hand any merge the card's own worker cannot run, such as one whose
worker is parked, to a merge worker, a new Herdr session. Read
[references/merge-worker.md](references/merge-worker.md) first, and
push a conflict merge only after the `pull-request` privacy review.

## Hand off the hub

When you hand the hub to a new session, write its handoff with
`herdr-handoff`. Read
[references/hand-off-hub.md](references/hand-off-hub.md) for the
handoff command, naming, and what it checks before and after. A
regent hub also reads regent-hub.md's Hand off first.

## Rules

- Never answer an approval or question shown in another session's
  pane, run `pde-pr-approve`, or set `PDE_GH_WRITE`.
- Never do a worker's task yourself, even when the user asks you to
  manage it. Send it to the worker that owns it. When you need a
  tool, have a worker build it.
- Hand every piece of work to a new Herdr session, as The sessions
  says or, for a merge, merge-worker.md. Never hand it to a subagent.
  The user cannot watch or steer one, and it dies if your process exits.
- When the user asks to delegate, follow `delegate` instead, and show
  the result in your own pane. When the user asks to hand off, never
  delegate: the user chose where to watch the work.
- Card reviews are the other exception. Start the reviewers that
  `card-writing` asks for as subagents, since you need their findings
  before the user sees the card. Start them again after an interrupt.
  In a regent hub, which has no subagent tool, start them as
  regent-hub.md's Card reviewers says.
- Hand a small chore that `model-routing` counts as a local job to a
  worker on the local model, as that skill says. Never hand it to a
  cloud subagent.
- When the user hands you a worker that was told to wait for the
  user's yes on routine steps, send it new rules at once: do routine
  steps without asking, report to the hub, and bring other questions
  to the hub instead of its pane. Approvals that only a human may give
  still go to the user.
- Start every status that lists what waits on the user with the
  board line from `hub status`.
- Write to the user only when the user must act or decide, in one
  short message per turn, by `status-updates`. Keep the detail in
  `<run folder>/notes.md`. The user reads your pane while news keeps
  arriving and cannot keep up with a fast stream.
- Follow the user's word at once, except the first rule above. Add
  it with `hub rules add`, tagged `(until: never)`, or with its end
  for a rule about this run only, such as the order two pull requests
  merge in. When a never-ending rule holds in later runs, offer once
  to fix the skill's text. A worker writes it, as
  [skill-fix](../skill-fix/SKILL.md) step 3 says.
- During an auto run, answer "status update" with the output of
  `hub auto now --run "<auto run folder>"`, word for word, then your
  own news. The `auto-run` skill covers the rest of the run.
- When `hub next` prints `hand off now`, or `hub status`'s first
  line says `hand off now`, hand off the hub as Hand off the hub
  says. After your context is summarized, use the
  `herdr-handoff` skill to offer the user a new session. Offer once.

Read [references/evaluation.md](references/evaluation.md) only when
testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above,
except that you still never answer an approval or question shown in
another session's pane. When the user corrects how you run the hub,
pass messages or merge, follow [skill-fix](../skill-fix/SKILL.md)
with the skill name `herdr-hub`, as Rules says on the user's word.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
