---
name: daily-shutdown
description: Runs the user's end-of-day shutdown. Reads the day's
  notes, drafts tomorrow's tasks, evening ideas, what was learned and
  any handoff notes, waits for the user to approve the draft's exact
  text, then adds each block to the note this PC's settings name, one
  at a time, through obsidian-daily-note. A midday run shows the
  draft and a day review and writes nothing to the daily note, and
  the evening run goes on from that draft. Use when the user asks to
  do the shutdown, to close out the day, or for a midday draft of the
  shutdown. Do not use it for a day review alone; session-review owns
  that. Do not use it to close out one session; conclude-session owns
  that. Do not use it to add one section to the daily note;
  obsidian-daily-note owns that.
metadata:
  pde-workflow: "true"
  scope: personal
---

# Daily Shutdown

At the end of a day the user asks for "the shutdown". The
shutdown is a short note on what comes next and what the day taught.
This skill drafts the shutdown from the day's notes, has the user
approve the exact text, and then writes it. Around midday the user
may ask for a midday draft, which this skill saves and shows early
without writing it to the daily note. It owns the note's blocks and the
order of approval and writing. The `obsidian-daily-note` skill does
each write. The Usage block's numbers come from the review files
that `session-review` saved.

## Inputs

- This PC's settings, the `daily_shutdown` object in
  `~/.config/pde/config.json`. The user adds it by hand. When
  `pde-installer` rewrites the file, it keeps keys it does not set.

  ```json
  {
    "daily_shutdown": {
      "destination": "daily-note",
      "sources": [
        "~/.local/state/herdr-hub.*/notes.md",
        "~/notes/board-summary.md"
      ]
    }
  }
  ```

  - `destination`: where the approved blocks go. `daily-note` means
    the calendar day's note in the default vault, written through
    `obsidian-daily-note`. No other value works yet. Leave out
    `destination` to only draft.
  - `sources`: the files to read, as paths or `*` patterns. A path
    may start with `~`. When `sources` is missing or empty, read no
    source file and say so in step 4's message.
- The drafts in `~/.local/state/pde/shutdown/`, one per day.
- Today's session reviews in `~/.local/state/pde/session-reviews/`,
  for the usage numbers. These are the files whose names start with
  `<date>`. In a run before 04:00, also take the files that start
  with the calendar date, since a review saved after midnight takes
  the new date.

## The shutdown day

The shutdown day is the day a run closes. A run that starts before
04:00 closes the day before, since the user often does the shutdown
after midnight. Without this rule, a shutdown at 00:30 would start a
new draft and miss that day's midday draft. Print the day in the two
forms the steps use:

```bash
date -d '4 hours ago' '+%F %Y%m%d'
```

In this skill, "today" means the shutdown day. `<day>` is its first
form, such as `2026-03-02`, and `<date>` its second, such as
`20260302`.

The daily note is the one exception. `obsidian-daily-note` writes
only to the calendar day's note, so after midnight the blocks go to
the new day's note. Say so in step 4's message.

## The draft

Each draft is `~/.local/state/pde/shutdown/<date>.md`. It starts
with two status lines, then the
blocks. Each block is a `## <heading>` line, a blank line, then its
content:

```markdown
Approved: no
Written: none

## Tomorrow

1. Review the retry pull request. Start with the comment
   on the timeout test.
```

- `Approved:` turns to `yes` when the user approves the text.
- `Written:` lists, in order, the heading of each block that
  `obsidian-daily-note` added, such as `Written: Tomorrow, Handoff`.

The status lines tell a later run what reached the note, since this
skill never reads the note itself.

## Steps

### 1. Read the settings

```bash
jq '.daily_shutdown // empty' ~/.config/pde/config.json
```

When `destination` is missing or is not `daily-note`, this run only
drafts. Step 4 then asks no question, and nothing is written.

A midday run also only drafts, whatever the settings say. A run is
a midday run when the user asks for a midday draft of the shutdown,
such as "midday review and draft" or "midday shutdown draft". The
clock does not decide it, since a run may start at any hour. A
request for a day review alone, such as "midday review", goes to
`session-review` instead. Every other run is an evening
run, at any hour, and it writes as the settings say. The midday
draft lets the user see the day so far and correct it early, and the
evening run starts from it, as step 3 says.

### 2. Read the day's notes

1. Among the drafts before today that say `Approved: yes`, read
   the one with the latest date in its file name. Skip drafts the
   user never approved, since they may hold tasks the user turned
   down. Its Tomorrow list shows what today was meant to do. Read
   this draft in place of a daily note, as Guardrails say.
2. Find each file that a `sources` entry matches and that changed
   today. When today's draft exists, find only the files that changed
   after the draft did, since the draft holds the rest. Run this once
   per entry, with the entry in place of `<entry>`. When today's
   draft exists, replace `-newermt <day>` with
   `-newer <draft path>`:

   ```bash
   bash -O nullglob -c 'for f in <entry>; do
     if [ -e "$f" ] &&
       [ -n "$(find "$f" -maxdepth 0 -type f -newermt <day>)" ]
     then echo "$f"; fi
   done'
   ```

   Quote a space inside an entry, but never `~` or `*`, so bash
   still expands them, such as `~/"My notes"/*.md`. `nullglob` drops
   a pattern that matches nothing, where zsh would stop with an
   error. When an entry prints no file, say so in step 4's
   message, except when today's draft exists, since then an entry
   with no newer file is normal. Read no other source file,
   since the settings list the ones the user chose.
3. Read only the new lines of each file found, since a source such
   as a hub's notes file keeps every day and grows past what a
   session can read. Run this for each file, with `<from>` set to
   `<day>`. When today's draft exists, set `<from>` to the draft's
   last change instead, from `date -r <draft path> '+%F %H%M'`:

   ```bash
   awk -v from='<from>' '
     /^## [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]$/ { day = $2; next }
     day != "" {
       t = match($0, /^- [0-9][0-9][0-9][0-9] /) ? substr($0, 3, 4) : "9999"
       if (day " " t > from) print
     }' <file>
   ```

   It prints the lines under each `## YYYY-MM-DD` heading from
   `<from>` on. A line that starts with a time, such as
   `- 1405 merged the fix`, counts at that time. A line with no time
   counts at the end of its day, so it prints on its day and is not
   lost. When the file has no such heading, it prints nothing; read
   that file whole.
4. From each of today's session reviews, take its title, the words
   after `# Session review: ` on its first line, such as `Upload fix`.
   Take three numbers from its Numbers section: tokens read, peak
   context and model steps. Copy each number as written.
   Never run `session-review`'s `session_stats.py`, and never count
   tokens yourself. A second count would not match the review.

### 3. Write the draft

Load `obsidian-daily-note` now, since its Block Rules and Privacy
section shape what the blocks may hold.

When today's draft exists, an earlier run today wrote it, such as a
midday run. Keep its text and its `Written:` line, since the user
may have changed or removed text, and never add back what is gone.
Change only blocks that `Written:` does not list:

- Add what the sources read in step 2 say, in the block the list
  below gives it, since those sources changed after the draft.
- Drop or update a Tomorrow task that those sources show as done or
  moved on. Carry over nothing more from the last approved draft,
  since the first run today did that.
- Write the Usage block again from all of today's session reviews,
  since its lines are copied numbers. When the user emptied it,
  leave it empty.

Any change sets `Approved:` back to `no`. When no draft exists for
today, write a new one with `Approved: no` and `Written: none`.

Keep the draft out of the vault, so sync never copies text the user
has not approved. Write these blocks in this order:

1. Tomorrow: a numbered list of tasks. Give each task its next
   step, such as the command to run or the file to open first. In a
   new draft, carry over each task from the last approved draft's
   Tomorrow list that today's notes do not show as done, and write
   it by the plain-words rules below.
2. Evening ideas: ideas from today's notes that the user may think
   over after work. Leave it empty when there are none.
3. Learned today: one bullet per thing learned. End each bullet with
   its source, such as a pull request, a doc or a command's output.
4. Handoff: notes for whoever picks the work up next, such as a
   change that waits on a review. Leave it empty when there are
   none.
5. Usage: one line per session review from step 2, in this form,
   with no other words:

   ```text
   <title>: tokens read <n>, peak context about <n>, model steps <n>
   ```

   Leave out the review's other details, such as the parts in
   parentheses. Leave the block empty when today has no review.

Keep each block within the Block Rules of `obsidian-daily-note`.

Write every block except Usage in plain words, as `plain-direct-english`
says for a reader who followed none of the task. The draft is
stricter, since the user reads it later, when the sessions are gone
and their names, labels and keys mean nothing:

- Leave out a session's name, such as `abc-12-impl-2`.
- Drop an item that only names a session.
- Leave out the short labels a source file puts at the start of a
  line, such as N1.
- Let a card or plan key appear only inside a command the user runs,
  such as `n p ABC-12`, which opens a plan. Otherwise drop the key.
- Put a task's next step in its own sentence, not after a `Next step:`
  or `next:` label, since the label repeats on every line.

### 4. Get approval

Ask in every run that may write, even when the draft already says
`Approved: yes`, since the user may want a change before more blocks
reach the note.

Open the message with the facts that change what the user expects:
that this run only drafts and why, in a midday run that the evening
run will start from its draft, each `sources` entry that printed no
file, a missing approved draft before today, and, in a run before
04:00 that may write, that the blocks go to the new calendar day's
note. Then show the
whole draft in a fenced block, exactly as each block will be
written. Name the empty blocks that will be skipped, the blocks
`Written:` already lists, and the draft's path.

In a midday run, send today's day review as a second message after
the draft, since one message with both would be too long to read on
a phone. Load `session-review` and follow its Day review section,
with `--date <day>`.
When its day script fails or finds no steps, send what it says in
place of the day review; the draft still stands. Keep the day review
out of the draft, since the Usage block takes its numbers from
session reviews only. Send none in an evening run; the user can ask
`session-review` for one at any time.

When this run only drafts, ask nothing and end the skill.
Otherwise end with one question in the short form of the
`status-updates` skill, with lettered options, such as whether to
write the named blocks.

When the user asks for a change, edit the draft file, set
`Approved:` to `no`, and show the whole draft again. A block that
`Written:` lists is in the note already, so a change to it does not
reach the note. Tell the user to edit the note by hand, since this
skill never edits a note. When the user approves, set
`Approved: yes`.

A reply that asks for a change right after a midday run goes on with
that run. Edit the draft as above and show it again, without a new
day review since the cost has barely moved. Keep `Approved: no` even
when the user likes the draft, since only an evening run asks for
approval. When the user asks to write the draft now, say that the
evening run writes it, and that "do the shutdown" starts one.

### 5. Write each block

Skip this step in a run that only drafts.

1. For each block that has content and that `Written:` does not
   list, in the order of step 3, run `obsidian-daily-note` once with
   the block's heading and content. Skip each empty block.
2. That skill owns the write, so its own approval step still runs
   for each block. Pass its question to the user, and let the user
   answer it. Its heading and content must be the draft's text, word
   for word. When they differ, stop and tell the user.
3. Wait for each run's report before you start the next one. When
   the report says the block was added, add its heading to
   `Written:`. When it says anything else, write no later block,
   since the blocks must stay in order in the note.

## Output format

A full draft, with one empty block, before approval:

```markdown
Approved: no
Written: none

## Tomorrow

1. Review the retry pull request. Start with the comment
   on the timeout test.
2. Finish the backup script. Try it first with `--dry-run`.

## Evening ideas

## Learned today

- `find -newermt` takes a date, so it can pick files changed today.
  Source: GNU findutils manual.

## Handoff

- The docs change waits on a review of its pull request.

## Usage

Docs build: tokens read 9,412,880, peak context about 162,310, model steps 96
```

In a run that writes, the last message follows the `status-updates`
skill. It names each
block written, each block skipped as empty, each block not written
and why, the draft's `Written:` line, and the draft's path.

## Guardrails

- Write only through `obsidian-daily-note`. Never edit a note file
  yourself, since that skill checks the note and reads each write
  back.
- Never read a daily note yourself, today's or an earlier one, and
  never list the daily-note folder. Read the last approved draft
  instead, since it holds the text the skill wrote.
- Write only to the `destination` the settings name. When it is
  missing, write nothing, even when a vault and its daily note exist.
- Copy the Usage block's numbers from the session reviews. Never
  compute them.
- Keep each block within the Privacy section of
  `obsidian-daily-note`.

## When a tool is missing

- `~/.config/pde/config.json` or `jq` is missing: treat the settings
  as empty, as step 1 says.
- `obsidian-daily-note` is not installed: write nothing. Give the
  user the draft's path.
- No approved draft before today exists: draft from today's sources
  alone, and say so in step 4's message.

## Final checks

- The draft sits in `~/.local/state/pde/shutdown/`, not in the vault.
- The draft's name is the shutdown day's, so a run before 04:00
  went on with the day before's draft.
- You read only the lines step 2's `awk` command printed from each
  source with dated headings, not the whole file.
- A midday run wrote nothing to the daily note and sent today's day
  review, or what `session-review` said in its place, after the
  draft.
- An evening run kept the text of today's draft, added back nothing
  the user removed, and changed it only by the sources that changed
  after the draft and by today's session reviews.
- The user approved the exact text before any write.
- Each non-empty block not yet written went through its own
  `obsidian-daily-note` run, in order, and no block followed a
  failed one.
- `Written:` lists each block that was added.
- You read no daily note yourself.
- The usage numbers match the session reviews they came from.
- Outside Usage, each item says what it is in words a reader who missed
  the day understands.
- Outside Usage, no line holds a session name, a label such as N1 or a
  `Next step:` or `next:` label, and no item only names a session.
- Outside Usage, a card or plan key appears only inside a command the
  user runs.

## References

- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above,
except that you still never read a daily note. When the user corrects
how you draft, approve or write the shutdown, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name
`daily-shutdown`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
