# How /artifacts Works

`/artifacts` is a regent command in the hub's Pi chat. It lists the
plans, design docs and research notes that the hub's sessions wrote
and that wait on your review. You read each one at phone width, then
approve it, reject it or comment on it. Regent sends your answer to
the session that wrote it, so you never open a long vault path by
hand. `/artifacts --help` prints the keys in the chat.

The screen covers the bottom half of the terminal. The chat stays in
view above it, and the last row of Pi's footer, with the yellow count,
below it.

The words session, worker, parked, run folder, report and message
mean what the [hub dictionary](../../../hub/docs/reference/dictionary.md)
says.

## Where the List Comes From

Regent reads only what the hub already records. It never walks a
working tree, and it never runs `hub status`, which can take a minute.

1. The run folder. Regent uses the `DIR` of the `hub next --run DIR`
   it keeps running, or else the pane's `HUB_RUN`. Without either,
   `/artifacts` prints `no hub run folder` and opens nothing.
2. The sessions. `herdr agent list` gives each running session but
   the hub itself. The parked records in
   `~/.local/state/pde/hub/parked/` add each parked session that is
   not running again. When `herdr agent list` fails, the screen names
   the failure, and `r` tries again.
3. Each session's card. A session whose name starts with a card key,
   such as `demo-12-retry` for `DEMO-12`, keeps that card while the
   card is open. Otherwise regent takes the first open or in-review
   card that the session's newest report names, and else keeps the
   name's card. A parked record names its own card. Card keys, stages
   and next steps come from the board snapshot,
   `~/.local/state/pde/hub/board-snapshot.json`, which each
   `hub board` read saves.
4. What each card names. `card show KEY --json` gives the card's plan
   links, its `[[DESIGN-...]]` and `[[RESEARCH-...]]` links in any
   section, and the design and research note names its Log quotes.
   `nobs find` finds each note in the vault.
5. What each session's reports name. The `report-NAME.*` files in the
   run folder, read ones included, may link a design doc or research
   note, quote its name or give its full path. Regent drops a name
   that `nobs find` cannot find, since report text is prose.

A design doc's part pages have no row of their own. A part page sits
in the main page's folder and is named for it, such as
`DESIGN-Retry uploads - UI.md` beside `DESIGN-Retry uploads.md`. The
reader shows the parts after the main page, in the order in which the
main page links them. A card that links only a part page lists its
main page.

Only plans, design docs and research notes list. Handoffs and reports
never do.

### Which Cards List

A card lists its artifacts only while it waits on you. Its stage in
the snapshot must be Draft or Active, and its next step must be yours
(`needs_owner`), such as answering a question. A card whose next step
is a pull request review lists nothing, since you review the pull
request, not its docs. So a card lists nothing while its worker builds
from its docs, and nothing once it is in review, done or dropped.

This rule stands in for a review state on each doc, which no record
holds. So a card's docs list while the card waits on you for anything
but a pull request review, even a question that is not about its docs.

- A session with no card lists the notes its reports name.
- A card the snapshot does not know, such as one a parked record names
  after the card was deleted, lists nothing.
- Without a snapshot, every card lists.

## What the List Shows

At 40 columns the list looks like this:

```text
─ Artifacts ───────── 1/3 · 2 sessions ─
retry-plan  DEMO-12
>   plan     DEMO-12 Retry uploads
    design   Retry uploads
sync-research
    research Sync issues
y approve  n reject  ^g edit  r reload
j/k space/b move  enter read  esc close
```

- The title gives the selected artifact's place, the number of
  artifacts and the number of sessions that have one.
- A heading names the session and its card. The artifact rows under it
  give each file's kind and its note name, without a `DESIGN-` or
  `RESEARCH-` prefix.
- Each file lists once. When several sessions name it, such as each
  worker a card had, it lists under the session whose newest report in
  the run folder changed last. Your answer goes to that session.
- The file that changed last comes first, whichever session it belongs
  to. A doc counts as changed when any of its pages changed. Each run
  of one session's rows gets a heading, so a session can have several
  headings.
- A row that cannot open reads `missing:` and the reason, such as
  `not found`, `ambiguous name` or `card show timed out`. Missing rows
  come last.

The list opens at once and fills in as each card is read. Regent keeps
each card and note it read until Pi reloads regent, so a second
`/artifacts` shows the list at once. `r` reads every card again. A
card or note whose read timed out or failed is read again the next
time.

### Only Files That Wait on You

The list leaves out each file you decided:

- An approved file never lists again.
- A rejected file lists again once it changes, so a draft its agent
  revised comes back for review. For a design doc, a change to any of
  its part pages counts.
- A decision belongs to the file, not to the row, so it hides every
  row of that file, under each session.
- A row you decide while the screen is open stays in view until the
  next list. A green check marks an approval and a red cross a
  rejection.

Regent saves each decision in
`~/.local/state/pde/regent/artifact-decisions.json`, under
`XDG_STATE_HOME` when it is set, so decisions last after Pi reloads.

### The Yellow Count

The count sits at the end of the footer's status row, in yellow, as
`3 art` in this row:

```text
opus-5-5 · 09:41 · 2 unread · 3 art
```

It counts the files the list would show. Missing rows do not count.
The count is gone while it is 0 or the list cannot be read. The row
leaves out the thinking level and the word `updated` before the
clock. So with a short model name, such as `opus-5-5`, and a clock,
two-digit counts still fit a 37-column phone screen. Pi cuts a row
that is still too wide at its end, such as one with a longer model
name or `no news`.

Regent reads the list in the background 30 seconds after each read
ends, and every tenth background read reads every card again. A
decision lowers the count at once, with no new read.

## How Your Answer Reaches the Session

`y`, `n` and a comment each send a message with
`hub send NAME MESSAGE --run DIR`. NAME is the session whose row you
picked. The message names the file only, with no folder and no text
from the file:

```text
Regent: the user approved your artifact.
Artifact: DEMO-12 Retry uploads.md
Decision: approved
Answer in your next report.
```

```text
Regent: the user commented on your artifact.
Artifact: DESIGN-Retry uploads - UI.md
Scope: line 12
Comment: keep the second card
Answer in your next report.
```

`hub send` delivers the message to the session's tab, or holds it
until the session can take it. A parked session first reopens in a new
tab. When the session handed off its card, the message goes to its
successor. The agent answers in its tab and in its next report, which
the hub reads.

Regent shows the line `hub send` printed, green when the message
arrived or is held and red otherwise. It waits up to 60 seconds,
since reopening a parked session takes a while. Until the send ends,
keys wait and Esc does not close the screen, so you see the result.

- After a sent approval or rejection, regent saves the decision. A
  decision that was not sent is not saved, so the file stays in the
  list.
- After `not sent`, nothing arrived. A comment's draft stays,
  read-only. `r` sends it again and `e` edits it.
- After `unsure`, the message may have arrived. A comment's draft
  stays, and the screen says `Do not send it again yet`. It offers
  `e` but no `r`. A timeout or any other failure also counts as
  unsure.

A comment saves no decision, so the file stays in the list until you
approve or reject it.

### Comments Name Source Lines

`c` comments on the line under the cursor, and `f` on the whole file.
The reader shows markdown as Pi shows agent output, so one source line
can take several screen rows. Some rows, such as a table border, come
from no line at all. Regent maps each screen row back to the line of
the file it came from, or to the line above for such a row. So
`Scope: line 12` names line 12 of the file. The reader's title shows
that line, as in `L 12/40`.

## Reading and Editing

Enter opens the selected artifact in the reader. The reader opens only
a file inside the vault folder that `nobs vault path` prints, of at
most 2 MB. Tabs become two spaces, and each other control character
shows as `?`, so a file cannot move the cursor or change colors.

For a design doc with part pages, the reader's title shows the page
before the line, as in `p 2/9 · L 12/40`. `p` shows the next page and
`P` the one before. The last page turns to the main page, and `P` on
the main page shows the last part. On a part page, `c` and `f` comment
on that page's file, and ctrl+g edits it. `y` and `n` decide the whole
doc on any page, and their message names the main page's file.

ctrl+g opens the file in `VISUAL`, else `EDITOR`, else `nano`, as Pi's
own ctrl+g does. When the editor exits, the reader shows the file as
the editor left it.

## Keys

These match `/artifacts --help`:

| Key | Does |
| --- | --- |
| `j`/`k` | move one artifact in the list, or one row in the reader |
| space/`b` | page down or up in the list or the reader |
| swipe | scroll the list or the reader, as the mouse wheel does |
| Enter | read the artifact |
| `p`/`P` | show the next or previous page of a doc with part pages |
| `y` | approve the artifact |
| `n` | reject the artifact |
| ctrl+g | open the artifact in `VISUAL` or `EDITOR` |
| `c` | comment on the current line |
| `f` | comment on the whole file |
| `\` Enter | a new line in a comment |
| `r` | read every card again, or retry a failed read or send |
| `e` | edit a draft after a failed send |
| Esc | back, then close |

Down and Up do what `j` and `k` do, and Page Down and Page Up do what
space and `b` do. In the comment box, every printable key types, and
Esc drops the draft.

## In OpenCode

A hub that runs in OpenCode gets the same `/artifacts` from the
`pde-artifacts` plugin in `~/.config/opencode/`. It loads regent's
files from the copy in `~/.local/share/pde/regent`, so it lists the
same rows, sends the same messages, and saves decisions in the same
file as the Pi screen. A decision made in one shows in the other at
its next list read.

It differs from the Pi screen in these ways:

- It fills the whole terminal, as a screen of its own, and opens from
  OpenCode's home screen as well as from a session. Esc on the list
  goes back to where `/artifacts` was typed.
- It shows each artifact's markdown source, wrapped at spaces, instead
  of rendered markdown. A line comment names the source line the
  cursor is on.
- It has no ctrl+g, no swipe and no `--help`. The other keys are the
  same.
- It works only in the hub's own pane: the one `HUB_RUN` names, and
  the pane that the run's `.recorded-hub.json` names, which `hub next`
  writes. Workers also get `HUB_RUN`, and get no count.
- The count, such as `3 art`, shows above a session's prompt, and in
  the home screen's footer on a screen at least 60 columns wide.

An install with no regent copy, such as a client laptop, has no
`/artifacts` in OpenCode.

## Where the Code Is

The files are in `regent/`. Only the first two import Pi, so
`node --test` loads the rest, and the OpenCode plugin loads the
files it needs.

| File | Holds |
| --- | --- |
| `artifact-viewer.ts` | The Pi command and the yellow count |
| `artifact-screen.ts` | The half-screen overlay, the markdown reader, the wheel and ctrl+g |
| `artifact-service.ts` | The glue between a screen, the reads, the sends and the saved decisions, for both hosts |
| `artifact-panel.ts` | The screen for a host without Pi, drawn as colored parts, and its key mapping |
| `exec.ts` | The `Exec` type and a child process version of it |
| `artifacts.ts` | The list rows, every key rule (start at `pressScreenKey`), the messages and the `hub send` results |
| `artifact-sessions.ts` | The sessions, their cards and which cards list, from Herdr, the parked records, the board snapshot and the reports |
| `artifact-source.ts` | The card and note reads, the part pages, one row per file, and the file read behind the reader |
| `artifact-decisions.ts` | The saved approvals and rejections |
| `artifact-send.ts` | The `hub send` call |
| `artifact-help.ts` | The `/artifacts --help` text |
