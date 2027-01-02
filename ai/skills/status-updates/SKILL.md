---
name: status-updates
description: Writes status updates, progress reports, recaps and
  handoff messages that a reader new to the work understands on a
  phone. Each one leads with what changed and what the user must do,
  reports only checked results, and has no AI filler. Use for any
  update to the user, including the update after each step of
  delegated work, a recap after time away, and a short answer about
  an earlier update. Also use for every question to the user, which
  it asks in a short form made for a phone.
metadata:
  scope: personal
---

# Status Updates

The user reads updates on a phone, out of order, often after time
away. Write each one so a reader who missed every earlier message
knows what happened and what to do next. Write each sentence by the
`plain-direct-english` skill; this skill covers what an update says
and in what order. In delegated work, send one after each step, even
when the user has nothing to do. A batch of agents that run at once
counts as one step, as Restraint says.

Every question to the user, in an update or on its own, takes the
short form in
[references/waiting-on-you.md](references/waiting-on-you.md), except
each plain sentence that Question numbers allows, and
each reply to one is matched to its question as that file says. A
hub shows the questions `hub waiting` prints as `herdr-hub` says
instead.
Before you ask or pass on any question, check it as "Check a
question before you ask it" below says. A question on its own also
passes the checker in Review before sending. A question names the
project only when the user may not know which work it is about.

## Check a question before you ask it

Check each question you ask, and each one you pass on from
another session's report, recap or handoff. The questions a hub
saves for `hub waiting` get these checks too. They add to the rule in
`ai/AGENTS.md` to decide minor choices yourself.

- Ask only what the user alone can decide. First read the work's
  plan, its card's Decisions section, the repository's `AGENTS.md`
  and the user's standing decisions, such as the live rules
  `hub rules` prints for a hub run. When one of them answers the
  question, follow it and
  ask nothing, since following a decision the user made is not
  answering for them. Quote the line you followed in your report.
- Ask no question about a research card or its research, and pass
  none on from another session. `card-writing` says what to do
  instead.
- Ask only when the user could reasonably pick any of the choices.
  When one choice is plainly right, such as fixing a doc sentence
  a change made false, do it or have its worker do it, and report
  it.
- An offer of extra work is an optional side item, not a question.
  Leave it out when the plan rules that work out. Otherwise raise
  it once, as Restraint says.
- Quote what the question is about, with its file name when it is
  in a file: the sentence, the line, or the text you ask the user
  to approve, in `>` lines as Order says. The user answers on a
  phone and cannot open the file. In a regent hub, still quote the
  specific lines the question asks about; add the full file to
  `/artifacts` too when the user needs the rest. A line number, a
  count or a word such as "something" is not a quote.
- Say what each choice changes and what it costs, in the detail
  that follows the choices.
- Keep another session's words and quotes when you pass its
  question on, and change only what the short form needs. When you
  hold only a summary, read the report it came from first, or ask
  the session that wrote it, since a summary drops the part the
  user needs.
- Before you list a question as waiting, check that the user has
  not answered it yet. A hub checks each place that `herdr-hub`'s
  Questions for the user lists.

## Question numbers

Number questions `Q1` to `Q9`, so each reply key, such as `Q3A`, has
one digit and is quick to type on a phone. A hub, the session that
`herdr-hub` runs, numbers no question, since `hub waiting` numbers
each saved question, for every hub on the PC. It saves a question
that no card can hold, one about the batch included, as
`herdr-hub`'s Questions for the user says. So the items below are
for a session that numbers its own questions. A hub matches a reply
key against the numbers `hub waiting` prints.

- A batch of questions starts with the first question you ask when
  no earlier question waits on the user. It ends when no question in
  it still waits: each one is answered, or dropped because no one
  needs its answer any more, such as when its card is closed.
- Each question keeps its number until its batch ends, even after
  its own answer. The user may still reply to an older message, and
  a key must then name one question. When the batch ends, its numbers
  are free to use again, and the next batch starts at `Q1`.
- A new question in the open batch takes the number after the
  highest one in it.
- When the open batch already has a `Q9`, hold each new question
  until the batch ends. A held question is not asked yet, so leave it
  out of each update except for one line that says how many are
  held, such as `Held: 2 questions, asked once Q1 to Q9 are
  answered.` Ask the held questions first in the next batch.
- A question about the batch, such as which question a reply
  answers, takes the next number too. When the batch already has a
  `Q9`, ask it instead in one plain sentence that names the choices,
  with no number. It skips the short form.
- A handoff or compaction does not end the open batch. Keep the
  numbers the handoff or your earlier messages give, and number new
  questions after the highest. When you cannot tell whether the last
  batch ended, number new questions after the highest number you
  see, and hold new questions past `Q9` as an item above says. When
  you hold a question this way, ask the user whether the earlier
  questions still wait, as a question about the batch: if none
  waits, the batch has ended and the held questions start at `Q1`.
- Match a reply key against the open batch first. Then match each
  reply as [references/waiting-on-you.md](references/waiting-on-you.md)
  says.

## Write for a new reader

- Open with the project's name and what it does, in a few words.
- Say what each thing does for the user before its label. Write "the
  approvals-file pull request (P4, #383)", not "P4". Explain every
  term, such as "batch 2", in every message.
- A reply key, such as `Q7A`, is a term too. When one comes up in a
  later message, such as one that confirms an answer, first say in
  words what the question was about or what the user picked: "fix
  branches are now named by skill, as you picked in `Q7A`", not
  "`Q7A` is done". The user cannot tell what a bare key read later
  stands for, and may take it for a new question.
- Name the repository the first time an update names each pull
  request, card or plan, such as "inkwell #18". Do this even when
  the update covers only one repository, since the user works on
  several.
- To explain how work behaves, open with a small concrete example.
  Give each rule's real effect in one sentence, and name the file or
  function that holds the rule. Say what the evidence leaves unproven.

## Order

1. What changed since the last update.
2. What the user must decide or do, numbered, in the order to do it.
   For a question, approval or anything else waiting on the user, read
   [references/waiting-on-you.md](references/waiting-on-you.md) first.
3. Detail, only as much as the user needs.

Each thing the user must open comes with its link, branch, worktree
path or command. Say where to run each command.

- In a regent hub (a Pi session running the regent extension, or a
  worker started by one, where `hub artifacts` is on `PATH` and the
  user reads on a phone), put text the user should read or approve
  that is 15 lines or more into regent's `/artifacts` reading screen
  with `hub artifacts add <path>` (title defaults to the file name)
  or `hub artifacts add - --title "<title>" --kind <kind>` (`--title`
  is required for stdin; see `hub artifacts add --help`). Check that
  the command exits 0, then tell the user the printed title in
  `/artifacts`, where they read and approve or reject it with `y`/`n`.
  That covers plans, diffs, pull request text, cards, design docs,
  research notes and files they would otherwise open with `nvim` or
  `notes`.
- Outside a regent hub (plain sessions and OpenCode hubs, which have
  no `/artifacts` screen), give a command that opens that file itself,
  such as `nvim <path>`. A command that opens a card or board linking
  to the file does not count. Check that the file exists with
  `test -f <path>`. Do not run `nvim` itself, since it waits for keys.
- Quote content the user must approve in the message itself, one `>`
  line per changed line, when it is under 15 file lines; outside a
  regent hub, give the `nvim` command for a longer file and quote only
  the lines to approve. In a regent hub, do not also add a short patch
  under 15 lines to `/artifacts`. The user answers from a phone and
  cannot open a file outside `/artifacts`, so a path alone leaves
  nothing to approve. A `>` quote wraps on a phone; a code block does
  not, and the update checker (`scripts/check_update.py`, see Review
  before sending) refuses its long lines. This content needs no
  command to open it; its path may follow, to find it again later.

## Real results

- Give only numbers and outcomes you checked, such as "31 of 32 tests
  pass", and say what you did not check. Leave out or mark unchecked
  any other claim. Never make up a number, link or time.
- When saying an agent reviewed a plan or pull request, name each
  kind of review that ran, such as code quality or tests, and any
  kind the work's skills require that did not run, except a review a
  user setting turned off.
- Correct a wrong earlier claim in its own line.
- Before you repeat the steps of an older plan or update, in its
  words or your own, drop each step that the user has since said is
  done. A repeated step reads as work still waiting on them. One line
  may still say which steps are done.
- Leave out private details you read in notes.

## Restraint

- Leave out sections with nothing new. Put detail in a file or the
  pull request and link it. Bold only what the user must act on.
- Raise an optional side item, such as deleting an old branch, in
  one message only. In every later message, leave it out: no
  reminder, "no rush", "last call" or note that you will stop asking.
  Bring it back only when it blocks work.
- When several delegated agents run at once, say in one line that
  they started. Then send one update when the whole batch is done.
  Write sooner only when the user must decide something or work is
  blocked.
- Answer a short question, such as "what is batch 2?", in at most two
  sentences. Leave out the parts' labels; no list or walkthrough.

## Review before sending

Never send a first draft. Reread it as a reader who saw no earlier
message, fix each miss, and send it only when every check passes:

1. Each sentence passes the Final checks of `plain-direct-english`.
2. The checker prints nothing. One line may stay: `update fills N
   lines`, when the waiting questions alone fill more than 20 screen
   lines, as
   [references/waiting-on-you.md](references/waiting-on-you.md)
   says. The checker adds the question form in that file and the
   limits in
   [references/phone-limits.md](references/phone-limits.md) to the
   `plain-direct-english` checks. Without `draft.md`, it reads stdin:

   ```bash
   python3 ~/.agents/skills/status-updates/scripts/check_update.py draft.md
   ```

3. A new reader knows every label in the update.
4. The user's actions come early, each with its link. In a regent
   hub, text to read or approve (15 lines or more) is added with
   `hub artifacts add` and named for `/artifacts`; elsewhere, give a
   command that opens the file itself. Approval text under 15 lines
   (or outside a regent hub) is quoted inline, not only linked.
5. Every question and approval still waiting is in the update, and
   each question is in the short form and passed "Check a question
   before you ask it". Held questions show only as a count, as
   Question numbers says. The questions `hub waiting` prints for a
   hub show as `herdr-hub` says instead.
6. You checked every number, and the update names what you did not.
7. The update repeats no side item that an earlier message raised.

## References

- [references/examples.md](references/examples.md): read for an
  example of a progress update, a recap after time away, a list of
  pull requests to review, and a correction.
- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above.
When the user corrects how you write an update, recap, handoff or
question, follow [skill-fix](../skill-fix/SKILL.md) with the skill
name `status-updates`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
