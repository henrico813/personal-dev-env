---
name: session-review
description: Reviews an agent session's token use, corrections
  worth writing into skill text, and work a local model could take.
  Scripts read a session's numbers and list-price cost, or a whole
  day's usage of all agent programs, so the review spends tokens only
  on judgment. A session review proposes at most three changes and
  changes nothing until the user picks. A day review saves a file
  with a day's list-price cost by token kind and by model, a table of
  its ten costliest sessions and at most three patterns, and sends a
  short summary. Use when the user asks for a day review or what a
  day of sessions cost, or
  asks to review this session for cost, token usage, efficiency, skill
  lessons or local model handoff. Do not use it to close out a
  session; conclude-session owns that. Do not use it for the
  shutdown's Usage block; daily-shutdown owns that.
metadata:
  pde-workflow: "true"
  scope: personal
---

# Session Review

The user often ends a long session by asking what made it costly,
which corrections should become skill fixes, and what a local model
could have done. A script prints the session's numbers in about 30
lines. You judge from those lines and the conversation, and propose a
few changes the user can keep for good.

## Inputs

- The session: the current one, or an ID the user names.
- This conversation, for the user's corrections and decisions.
- Other sessions, only when the user asks for corrections across
  them.

## Steps

### 1. Collect the numbers

Run the script, read-only, from anywhere:

    python3 ~/.agents/skills/session-review/scripts/session_stats.py

It reads the session it runs in through `hub transcript`. `hub` is a
command installed with these skills. `hub transcript --help` lists
the agent programs it reads and how it finds the session it runs in.
A subagent runs in its own session, so to review its parent it needs
the parent's ID in its prompt, passed as `--session <ID>`. When a
handoff also names the session's program, pass that name as
`--program <name>`, since an ID alone may not show its program.

The script prints totals, user messages and model steps, the peak
context, compactions, each skill with the step that first loaded it,
subagent tokens by model with the five largest subagents, commands
run more than once with the same text, and carry by tool with the
five largest carried outputs. An output's carry is its tokens times
the later steps that read it again, so it shows which outputs cost
the most. The peak is
approximate, because the claude-code provider logs some steps with
zero tokens and adds them to the next step; the script leaves that
next step out.

It also prints a list-price cost line for the session's own steps, the
session model's rates per million tokens, and a `subagents list-price
cost` line for its direct subagents. Each step is priced from OpenCode's
`~/.cache/opencode/models.json`, whatever program ran it, or from
`LISTED_PRICES` in `scripts/prices.py` for models that file lacks. The
cost line names the tokens of each model that neither prices. When
`models.json` is missing, the line ends with `no model list at
<path>`; say in the review that the cost leaves those steps out.
The cost is an estimate at API list price, not a bill.
Cache writes cost more than ten times cache reads, so
cost often follows tokens written to the cache, such as after a
compaction or a cache that expired, more than tokens read. Models of the
providers in `LOCAL_PROVIDERS`, also in `scripts/prices.py`, run locally
and cost nothing, so they add $0.00, and the day script's by-model list
calls them `free`. The cost line ends with each other model that has no
price, with its tokens of all four kinds. The total leaves those models
out, so the first line of each review message names them, as Output
format shows. To price one, add it to `LISTED_PRICES`.

For a whole day across all sessions, follow "Day review" below
instead of these steps.

Read the session yourself only for a fact the scripts do not print,
such as which files the session read. `hub transcript --session
<ID>` prints it as one line of JSON. Filter that line with `jq` or
`python3`, never print it whole, since it holds every message and
tool output. Its `entries` hold each user message, reply and
compaction, and each has a `kind` such as `reply`. A reply lists its
tool calls in `tools`, each with a `name`, `input` and `output`. Name
the query in the review, such as:

    hub transcript | jq -c '.entries[] | select(.kind == "reply")
      | .tools[] | select(.name == "read") | .input'

If the session script exits non-zero, review from the conversation
alone and say so at the top of the review and the message.

### 2. Judge

Write at most three proposals, ranked by list-price dollars saved.
Each one says:

- What changes, and where it would live: a skill pull request, a
  skill fix, or a rules file such as `AGENTS.md`.
- The saving in list-price dollars with its tokens beside it,
  measured from the script's lines or marked "estimate" with its
  arithmetic. Price the session's tokens with the script's rates
  line, and a subagent's with the dollars per token of the subagents
  cost line. For
  example, 30,000 tokens of output read again by 80 later steps is
  about 2.4M cache-read tokens, about $0.48 at $0.20 per million.
- Why it is worth keeping long term: it would help a different
  session next month. A one-time slip fails this test.

Drop any proposal on the Do not propose list below.

### 3. Fixes

List the corrections the user made in this session as a pick list.
Number them on from step 2's proposals: after three proposals, the
first fix is 4. Each number in a reply such as "1, 4" then names
exactly one item. In the review's other lists, such as the Fallback
map, the Efficiency map and Trials from step 4, use bullets. Then
only the items to pick carry numbers.
Keep only the corrections that pass "Check the correction" in
[skill-fix](../skill-fix/SKILL.md), and name the skill each would go
to. In the review file, give each a `Passes:` line on why it passes,
as [references/example.md](references/example.md) shows. Write each
fix the user picks by `skill-fix`, or for a skill in a repository's
`.agents/skills/` as `skill-development` says. Mine other
sessions only when the user asks, and only the sessions they name;
mining a day of sessions has used over 13M tokens.

### 4. Local models

The user wants local models able to run the whole workflow,
including the hub, its workers and session reviews, if cloud models
become unavailable.
While cloud models are available, local models should do work that
cuts cloud tokens. Answer both in two required sections, for each
role the session used, workers as well as the hub. A list of jobs a
script could check is not enough.
For each job, the stored trials find the weakest model that does the
job well, in the order of `model-routing`'s roles, from local to
strongest.

- Fallback map: for each role, such as hub, planner, implementer,
  reviewer or merge worker, the local model that would run it, what
  breaks, what would make it work, and the evidence, a measurement
  or a trial.
- Efficiency map: each large reading, sorting, summarizing or
  checking step a local model could do now, so the cloud model reads
  a short result. Give its tokens from the script or a named query,
  the check script for the local result, and the saving in
  list-price dollars, marked
  measured or estimate. A step that no script can check goes on the
  role `model-routing` gives it, often the cheap model.

Run the stored trials on the local model, then on the cheap model, as
`model-routing` picks them. Run each case at least three times on
each model, as [references/trials.md](references/trials.md) says. Give
each case's pass rate, with the model, effort and rules hash, in a
Trials section. If you ran none, say so there and why.

When the user corrected a mistake in a hub run folder's `rules.md`,
`rules-archive.md`, `notes.md` or older `decisions.md`, or in a card's
Decisions section, add a trial case for it: the situation before the
mistake, with the correction as its answer key. A case is review data,
like the review file, so add it without waiting for the user's pick, and
run it with the others. When no skill's text holds that correction yet,
also list it in step 3's pick list.

At least one of step 2's proposals, or one fix, helps a local
model take over a workflow. It may use cloud and local models
together, or a script that a local agent can run and that saves a
cloud agent tokens. Proposals from the two maps count toward step
2's limit of three.

To brief a local model on a local job, point to the `model-routing`
skill rather than restating its brief. Keep the cheap model apart
from the local model, as `model-routing` names them. Only the local
model still runs when cloud access fails.
For long, repetitive work, such as an audit that repeats one check
for each ticket, follow
[herdr-handoff's page](../herdr-handoff/references/cheaper-model.md)
to prepare it for a cheaper model.

### 5. Write the review and have it checked

1. Save the review as
   `~/.local/state/pde/session-reviews/<date>-<slug>.md`. Get the
   date with `date +%Y%m%d`. Use the sections in
   [references/example.md](references/example.md).
2. Start one fresh subagent. Give it the review file's path and the
   session ID. It reruns the script, redoes each proposal's
   arithmetic, runs only the queries the review names, and checks
   the proposals against the Do not propose list. It never reads
   message bodies and changes no file.
3. Fix or drop what it rejects. If you cannot start a subagent,
   check the review yourself and say so in the message.

### 6. Report

Send one short message by the `status-updates` skill, in the session
review format below. Then wait. Change nothing until the user answers.

A narrow question, such as "what could a local model have done?",
still gets the Fallback, Efficiency and Trials lines at the end. A
trial is a rerun from step 4, not work the session already did on a
local model. The reply to a narrow question also keeps the line that
points to the `model-routing` skill.

## Day review

A day review covers all of one day's sessions, such as when the user
asks what today cost so far, or `daily-shutdown` asks for one. It
reads only the day script's lines and proposes no change, so it
skips the steps above and their fresh check.

1. Run the day script. `--date` defaults to today. A day is this
   PC's local calendar day, up to now when it is today.

       python3 ~/.agents/skills/session-review/scripts/day_usage.py --date <YYYY-MM-DD>

   It prints:

   - a `day` line with the day's model steps and sessions;
   - the list-price cost line by token kind, which ends with each
     unpriced model and its tokens when there are any;
   - a `by model` list with each model's steps, tokens read and
     cost, costliest first;
   - a `costliest sessions` list of at most ten lines, costliest
     first, each with a session ID, its cost and its title.

   Each step counts on the day it ran, so a session that crosses
   midnight shows on both days, with each day's share of its cost.
   The script reads token counts only, not conversations.
2. Write at most three patterns, so the user reads only the largest
   causes. A pattern is one fact that
   explains the cost, such as one token kind or one model that makes
   up most of the cost. It may compare printed numbers, such as
   "cache writes were $11.20 of the $18.40", but gives no number the
   script did not print. Say nothing about sessions the list leaves
   out, since the script prints only ten, and nothing the lines do
   not show, since you read no conversation. When no fact stands
   out, leave out the Patterns heading in the file and the message.
3. Save the day review file as
   `~/.local/state/pde/day-reviews/<YYYYMMDD>.md`, named for the
   reviewed day, in the format below. Make the folder when it is
   missing. A later review of the same day replaces the file, since
   it holds more of the day. Keep it out of `session-reviews/`,
   since `daily-shutdown` reads each file there as a session review.
4. Send the day review message in the format below, by the
   `status-updates` skill. It leaves out the by-model list and the
   table to keep the message short on a phone; the file holds
   them. Copy each number as the script
   printed it.

Change nothing but the day review file. When the user asks what to
change, offer a session review of the costliest session, since only
a session's own numbers can show a saving.

If the day script exits non-zero, send its error and stop, since a
day review has nothing else to work from. When its `day` line shows
0 model steps, send one line saying the day, with its date, has no
model steps, and leave any earlier file for that day as it is.

## Output format

A day review file. `<date>` is the reviewed day as YYYY-MM-DD, and
every other `<...>` is copied from the day script:

    # Day review: <date>

    <model steps> model steps, <sessions> sessions.

    <the list-price cost line, as printed>

    ## By model

    - <provider/model>: <cost>, <tokens read> tokens read

    ## Costliest sessions

    | # | Cost | Session |
    | --- | --- | --- |
    | 1 | $<n> | <title> (<session ID>) |

    ## Patterns

    - <fact with its numbers>

The table has one row per session line the script printed, in its
order, numbered from 1. A model the script prints as unpriced or
free keeps that word in place of a cost.

A day review message:

    Day review of <date>: <model steps> model steps, <sessions>
    sessions. Unpriced: <provider/model> <tokens> tokens, ...

    <the list-price cost line, as printed>

    Costliest session: <title> (<session ID>) at $<n>.

    Patterns
    - <fact with its numbers>

    Full table, in two commands:

        cd ~/.local/state/pde/day-reviews

        nvim <YYYYMMDD>.md

Follow `status-updates` to add the day review file to `/artifacts`;
when not in a Pi/regent session, also print the "Full table, in two
commands" block above.

A session review message:

    Session review of <title>, saved to <review file path>. Unpriced: <provider/model> <tokens> tokens, ...

    <one line: list-price cost, tokens read, peak context, steps>

    Proposals
    1. <change> in <where it lives>. Saves $<n> list price, <n>
       tokens (measured).
    2. ...

    Fixes to write, pick by number
    <last proposal's number + 1>. <rule> -> <skill>

    Fallback: <the role least ready for a local model, and its fix>.
    Efficiency: <the largest step a local model could take, and its
    saving>.
    Trials: <each case's pass rate and the rules hash, or "none
    ran">.
    To brief a local model, see the model-routing skill.

    Reply with the numbers to apply.

In both messages, the `Unpriced:` sentence lists each model the
cost line names after `unpriced`, in its order, with the tokens the
cost line gives it. Leave the sentence out when the cost line names
no model.

## Guardrails

- Change nothing, including skills, fixes and rules files, until
  the user picks. The review file, the day review file and new
  trial cases are review data, so write them before the pick.
- Edit a shared rules file only when this session owns it or the
  user says so. Otherwise send the change to its owner, such as the
  session that coordinates the run.
- Never report a number the scripts or a named query did not give.
  Call each dollar amount list price, since it is not a bill.
- Never copy a secret from tool output into the review.

## Do not propose

- Skipping a skill that applies to the work, to save tokens. Loading
  a skill when the step that needs it comes, as a handoff may say, is
  fine; leaving it out is not.

When the user rejects a proposal as a kind they never want, offer
once, by [skill-fix](../skill-fix/SKILL.md), to add it to this list
as a fix. It holds in every review once the fix merges.

## When a tool is missing

- The session script fails, such as when `hub` is missing: review
  the session from the conversation alone and say so. A failed day
  script ends a day review, as Day review says.
- No subagent tool: check the review yourself and say so.
- `skill-fix` is not installed: list the fixes, and say they hold
  only in this session.

## Final checks

For a session review:

- The review's Numbers section matches the script's output.
- At most three proposals, ranked by list-price dollars saved, each
  with a saving marked measured or estimate, and where it would live.
- No proposal is on the Do not propose list or in a lesson that
  starts "Do not propose".
- The review has a Fallback map, an Efficiency map and a Trials
  section, covering every role the session used.
- A proposal or a fix helps a local model take over a workflow,
  as step 4 asks.
- Each dollar amount is list price, from the scripts.
- The fresh check ran, or the message says it did not.
- The message's first line names each unpriced model the cost
  line names.
- Nothing was changed except the review file and new trial cases.

For a day review:

- The day review file sits in `day-reviews/` and has the cost line,
  cost by model, a table of at most ten sessions and at most three
  patterns.
- The message has no table, at most three patterns, the `/artifacts`
  title, and (outside a Pi/regent session) the commands that open the
  file.
- The message's first line names each unpriced model the cost
  line names.
- When the day script failed or found 0 steps, the user got one
  message and no new file was saved.
- Each number in the file and the message is one the day script
  printed.
- Nothing was changed except the day review file.

## References

- [references/example.md](references/example.md): read before
  writing a session review file. The day review's formats are in
  Output format above.
- [references/trials.md](references/trials.md): read before running
  or adding trials in step 4.
- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above.
When the user corrects how you review a session or rejects a kind of
proposal, follow [skill-fix](../skill-fix/SKILL.md) with the skill name
`session-review`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
