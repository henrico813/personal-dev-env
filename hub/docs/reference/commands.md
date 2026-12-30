# hub commands

`hub --help` lists the commands, and `hub COMMAND --help` gives each
one's flags and an example. This page adds what each one prints and
when it exits with a code other than 0.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Done. The output lines go to standard output. |
| 1 | A tool such as Herdr, `card`, git or a file failed. |
| 2 | Wrong usage, such as a bad name or no run folder. |
| 3 | Not done, for the reason given. |

Each failure prints its reason to standard error, starting with
`hub: `. Usage mistakes caught before the command runs start with
`error:` instead. When a later step fails after an earlier one
finished, the reason reads `hub: DONE, but REASON`, such as
`hub: archived report-docs-fix.2214.read, but ...`, and the exit code
is the failed step's code.

## The run folder

The commands marked `*` in `hub --help` read the run folder from
`--run DIR`, else from `HUB_RUN`, else from
`~/.local/state/herdr-hub.*`. `--run` goes after the command name,
such as `hub note --run /tmp/run "merged #9"`.

Without `--run` or `HUB_RUN`, they take the one folder there whose
`hub next` runs now. When two or more run, they skip auto runs, which
have an `approved.md`. When none runs, they take the folder whose
`events.jsonl` changed last, and print
`hub: no hub next is running, so using DIR` to standard error.

They exit 2 with:

- `no run folder at DIR` for a folder that does not exist.
- `no run folder; no hub here wrote events yet, so pass --run DIR`
  when no folder is found.
- `no run folder; N hubs run here, so pass --run with one of DIRS`
  when more than one hub runs.

The `auto` steps never search. They take `--run DIR`, else
`HUB_RUN`, and exit 2 with
`no run folder; pass --run DIR or set HUB_RUN` without either.

The folder holds these files, among others:

- `report-NAME.md`: a worker's unread report.
- `report-NAME.HHMM.read`: a report the hub read.
- `notes.md`: the hub's log, one `- HHMM text` line per entry under a
  `## YYYY-MM-DD` heading for each day.
- `events.jsonl`: what `hub` has done, one JSON object per line.
- `sends/`: messages that wait or may not have arrived.
- `timed/`: messages that `hub at` stores until their time.
- `waits/`: one file per worker that waits on a long job.
- `rules.md`: the user's rules, one `- ` line each.
- `rules-archive.md`: ended rules and the old line of each changed
  rule, moved out by `hub rules prune` or by
  [`hub approval`](#approval).
- `rules-approved.json`: the SHA-256 of each line of `rules.md` that
  the user approved, which `hub rules import` reads.
- `rules-adopt-pending`: the installer's `{"until": DATE}` marker. Through
  DATE, rules with no approval in `rules-approved.json` stay live.

## --machine

`hub --machine LABEL COMMAND` sends Herdr calls to the SSH machine
saved in Herdr as LABEL. Only `status`, `send`, `flag` and `unflag`
take it. The others exit 2 with `COMMAND works on this machine only`.

## Environment

- `HUB_RUN`: the run folder, when `--run` is not given.
- `HUB_POLL_SECONDS`: how often `next`, `watch` and `handoff` check,
  default 5. A value that is not a number exits 2.
- `HERDR_SOCKET_PATH`: Herdr's socket, else
  `~/.config/herdr/herdr.sock`.

## Commands for workers

### report

`hub report [--run DIR] [--raw] [FILE]` writes `report-NAME.md` whole, from
FILE, or from standard input when FILE is `-` or left out. NAME is
the agent name Herdr gives the session that runs it, found by
`OPENCODE_SESSION_ID`, else by Pi's `PI_SESSION_FILE`, else by
`HERDR_PANE_ID`.

A report may start with a header, which is YAML between a first line
of `---` and the next `---` line:

```yaml
---
status: completed
summary: "Fixed the typo"
checks: [{ cmd: "make check", exit: 0 }]
---
```

| Field | Holds |
| --- | --- |
| `status` | Required. `checkpoint`, `completed`, `needs_input` or `blocked` |
| `summary` | One line |
| `checks` | `cmd` and `exit` for each check the session ran. `completed` needs one with exit 0 |
| `review` | From a reviewer: `verdict` (`approved`, `changes_requested` or `blocked`) and `commit`, the commit that was reviewed. Put `commit` in quotes, since YAML reads one made of digits as a number |
| `review.p0`, `review.p1` | Two counts the reviewer gives, each 0 when left out. They are saved as given |
| `follow_up_notes` | At most 3 notes, each with a `note` and a `file`. They are checked and not put in the event |

Any other field must be YAML the parser accepts. It stays in the
file and is otherwise ignored. A report whose first line is not `---`
has no header and is saved as plain text.

A report whose first line is `---` is always read as a header. With no
closing `---` line it is refused as
`report header: ---: no closing line`, and YAML that cannot be read is
refused as `report header: yaml: PROBLEM`.

`--raw` does not read the header, so a bad header is saved as plain
text. The event has no status, summary, checks or review. Use it for a plain report
whose first line is `---`, such as a note with front matter.

Each saved report adds a `report_recorded` event to `events.jsonl`
with the header's fields. When the command runs in a linked worktree,
the event also holds what git gives, which no header can set:

- `files`: each file that differs from the merge base with the
  default branch, uncommitted and untracked files included.
- `tree_hash`: the tree hash of `HEAD`.
- `dirty`: true when uncommitted or untracked files exist.

The default branch is the remote's `HEAD`, else local `main`, else
`master`. No fetch runs.

`tree_hash` is missing outside a linked worktree and when git failed.
`files` is then empty and `dirty` is false, and neither says anything
about the worktree.

A complete example is in `hub/tests/samples/report-with-header.md`,
with the event it produces in
`hub/tests/samples/report-with-header.event.json`:

```json
{"at":"2026-12-14T18:30:00Z","event":"report_recorded","name":"docs-fix","status":"completed","summary":"Fixed the report header check","checks":[{"cmd":"make check","exit":0}],"review":{"verdict":"approved","commit":"1a2b3c4","p0":0,"p1":1},"files":[],"dirty":false}
```

- Prints `report NAME written, N lines`.
- Exits 3 with `report header: FIELD: PROBLEM` for a header that
  fails its checks, such as an unknown `status` word, and writes
  nothing. `--raw` sends the same text as a plain report.
- Adds `worktree not recorded: REASON` when git fails. The report is
  still saved, and its event has no tree hash.
- Exits 3 with `empty report; nothing written` for empty text.
- Exits 3 with `run this command in your own Herdr pane` outside
  Herdr, or with `HERDR_PANE_ID names NAME, which runs another
  OpenCode session` when no agent runs that session. The line names
  the pane's program, such as `Pi`, or none for a program `hub` does
  not read.
- Exits 2 with `no file FILE; hub report takes no name, so pass FILE
  or -` when FILE is missing and holds no `/`, as in the old form
  `hub report NAME`.
- Adds `hub watch restarted` when the run has a hub and no watch
  runs, or `hub watch did not restart: REASON`.

### inbox

`hub inbox [--run DIR] NAME` prints the messages held for NAME and
counts each as delivered, so `next` never sends them.

- Prints `no held messages for NAME`, or `N held messages for NAME`
  followed by a `--- HH:MM` line and the text of each message.

### wait

`hub wait [--run DIR] NAME (--pid PID | --file PATH) --deadline
MINUTES` saves a wait in `waits/NAME.json` and returns at once. The
watch prods NAME once the process ends, the file changes or the
deadline passes. A new wait replaces the old one.

- Prints `hub watch prods NAME once pid PID ends or at HH:MM; end
  your turn now`, or the same with `PATH changes`.
- Exits 2 with an `error:` line unless exactly one of `--pid` and
  `--file` is given.
- Adds the same watch line as `report`.
- While the wait is open, `status` shows a NAME it would list
  `to-park` or `to-close` as `kept`, WHY `waits on a job`, so `clean`
  leaves it open.

The prod starts with `hub watch: `, such as
`hub watch: your wait ended, since pid 4242 ended. Check the job and
go on.`

## Commands for the hub

### status

`hub status [--run DIR] [--json]` prints the hub's line, the board,
the count per state, the unread reports and one row per session:

```text
hub kanban-hub-18 131k, user away since 17:51, watch running, hub next running
board active 5 of 16, in-review 19 of 12
blocked 1, oldest 8 days
open 6: 1 working, 1 hub, 1 flagged,
  1 kept, 1 to-close, 1 to-park; 1 parked
unread 2: demo-007-impl docs-fix

NAME                  STATE     CTX   WHY
docs-fix              working   152k  1 held, hand off
demo-007-impl         hub       98k   unread report
demo-009-auto         flagged   12k   blocked
demo-012-auto         kept      77k   unpushed in /home/u/wt/demo-012
review-kanban-hub-16  to-close  60k   report read
demo-090-auto         to-park   104k  -
demo-081-auto         parked    -     since 11-10 22:41

no session: DEMO-KB-004 active
```

- The hub's line adds `: hand off now` after its context at 150k or
  more.
- `user here` or `user away since 17:51` is the away state that
  `hub away` and `hub back` save. On another day the time carries its
  date, as in `user away since 2026-12-13 17:51`. When
  `~/.local/state/pde/away.json` cannot be read the line says
  `user here`, and a line at the end of the output, after a blank
  line, reads
  `away: away.json could not be read, so the user counts as here:
  REASON`.
- The pde-away plugin for OpenCode tells each session that the user
  is away, which is the away line. It saves the start time of that
  away period in `~/.local/state/pde/away-shown.json`. From ten
  minutes after the user went away, a line in the same place reads
  `away: no OpenCode session got the away line for 17:51; check the
  pde-away plugin` when that file names another start time or cannot
  be read. With no such file, as when the plugin is not installed, the
  line never shows.
- `watch` is this machine's `hub watch`, the one `watch start`
  checks. `hub next` is a `next` waiting for this run folder. Either
  can read `stopped`, as in `watch stopped, hub next stopped`. A
  `next` ends after each line, so the hub starts a new one right after.
- The board line is `board: REASON` when `card` fails.
- The `blocked` line shows only when a card is in that
  stage, which waits on people outside the team and has no limit.
  `hub next` never counts these cards.
- STATE is one of `working`, `hub` (waits on the hub), `flagged`
  (waits on the user), `kept` (finished, but WHY says what keeps it
  open), `to-close`, `to-park` and `parked` (no tab, can reopen). A
  session whose todo, active, in-review or blocked card has an open
  question is `flagged`, with WHY `open question`. A pick with no
  `Held:` line, which [picks](#picks) describes, does not count, since
  its work goes on without the user. An idle session whose card's work
  goes on and that never reported is `hub`, with WHY `never reported`,
  since the hub adopts it.
- `no session:` names active and in-review cards that no session works
  on.
- `--json` prints the same facts as one JSON object, except the away
  state, which `hub board --json` gives as `away_since`.

### next

`hub next [--run DIR] [--timeout SECONDS] [--json]
[--start-reviews]` waits until something needs the hub, prints one
line, or two with a warning, and exits 0. While it waits, it sends held messages. At most
once a minute it reads the board and finds finished sessions and the
cards a merge left open. It never closes or parks a session.

- `report NAME (hub 131k)`: NAME wrote a report.
- `missed report NAME (hub 131k)`: the report waited 10 minutes with
  no `next` line.
- `blocked NAME (hub 131k)`: NAME waits for the user.
- `no report from NAME after a prod (hub 131k)`: the watch prodded
  NAME once for a report it owes, and NAME sat idle 10 more minutes
  without it. `next` skips the line once NAME has reported since.
- `not sent NAME: REASON (hub 131k)`: a held message did not arrive.
- `unsure NAME: REASON (hub 131k)`: a held message may have arrived.
- `timed message to N sessions: PATH (hub 131k)`: a message stored
  with `at` reached its time and is held for each session. PATH is
  the `--file` given to `at`.
- `board over its limit: active 18 of 16, in-review 18 of 12 (hub 131k)`:
  active or in-review holds more cards than its limit.
- `hand off now: hub at 152k`: the hub should hand off now.
- `to-close NAMES: WHY; run hub clean`, or the same with `to-park`:
  sessions that finished, listed once.
- `card open after merge KEY: WHY (hub 131k)`: `card merged` left
  card KEY in its stage, and WHY is its reason, such as
  `3 unticked in Acceptance Criteria`. Each card prints once for each
  WHY. A new run prints it again until the card closes or gets a
  `next:` note.
- `no hub handoff for OLD -> hub adopt OLD (hub 131k)`: an older hub
  of the run is open, and no `handoff` named it. Each hub sees this
  once for each such OLD.
- `review started NAME (hub 131k)`, or
  `review not started for OLD: REASON; start it from FILE with
  herdr-handoff (hub 131k)`: only with `--start-reviews`, the session
  review of an old hub whose tab closed.
- `replaced by a newer hub next`: another `next` took over.
- `timeout (hub 131k)`: nothing came before `--timeout`.

Each report version, blocked state, timed message and board crossing
prints once.
`(hub -)` means the hub's context is unknown. When Herdr gives the
hub's pane no name, as it can after the hub's OpenCode restarts, a
second line follows every news line:
`hub pane has no name -> herdr agent rename PANE NAME`. `hub status`
prints the same line with its problems. The context is still read
by pane ID. `hub handoff`, `hub adopt` and `hub watch start` stop
with that line until the pane has a name again. `--json` prints one object with the same facts, the
second line as `hub_warning`:

```json
{"news":"report","name":"docs-fix","detail":null,"hub_context_tokens":131204,"hub_warning":null}
```

### send

`hub send [--run DIR] NAME (MESSAGE | --file PATH)` sends now when
the session can take it, and otherwise holds the message for `next`.
Each delivered message starts with `hub: `, so the worker tells it
from the user's own words.

- `sent NAME`: delivered.
- `held NAME: WHY`: held, where WHY is `it is blocked`,
  `the user is in its pane`, `1 older message waits`,
  `KIND takes messages when idle` or `its state is unknown`.
- `reopening NAME; held until it starts`: NAME was parked.
- `sent OTHER (NAME handed off to it)`: NAME handed off on its card.
- Exits 1 with `not sent NAME: REASON`, or with
  `unsure NAME: REASON; see sends/FILE` when it may have arrived.

### at

`hub at [--run DIR] HH:MM (--to NAME... | --all) --file PATH` stores
the message in `timed/` for HH:MM today, in this machine's local
time. At that time, `next` holds it for each session and sends it as
it sends other held messages. `--all` means every live worker found
at that time: a session on a card or that has reported, never a hub.
Deleting the stored file cancels the message.

- `at 20:00 to NAMES: FILE`, or `at 20:00 to every live worker: FILE`:
  stored, where FILE is the stored file.
- Exits 2 with `20:00 has passed today; give a later time` for a time
  not after now.

### read

`hub read [--run DIR] NAME [--note TEXT [--card [KEY]]]` prints
NAME's report, renames it to `report-NAME.HHMM.read`, and ends with
`unread: NAMES` or `unread: -`.

- `--note TEXT` adds a timed line to `notes.md`.
- `--card` also adds the note to the card's Log, with the key in
  NAME or the KEY given.
- Exits 3 with `no unread report from NAME`.
- Exits 2 with `NAME holds no card key; pass --card KEY`.

### note

`hub note [--run DIR] TEXT` adds `- HHMM TEXT` to `notes.md`, after a
date heading on the day's first line. Prints `noted HHMM`.

### rules

`hub rules [--run DIR]` prints each line of `rules.md` but the rules
that ended, then `N live rules, M ended`. A rule is a line of
`rules.md` that starts with `- `. The list shows each live rule as its
number, a dot and its text, such as `2. keep app logs for a day`, and
any other line, such as a heading, as it is.

A rule is live only when the user approved it, which
`rules-approved.json` records by hash. The rules with no approval
print after the other lines, under the heading `Unapproved`. Each
keeps its `- ` and takes no number, and the live count leaves it out.
The count line and any warnings follow them:

```text
1. keep app logs for a day
Unapproved
- hand-written rule
1 live rules, 0 ended
```

The installer writes `rules-adopt-pending` in each hub folder made
before rules needed the user's yes. Through its date, the rules with
no approval stay live and take numbers, and a warning follows the
count, such as
`2 unapproved rules stay live through 2026-11-20; run hub rules import`.
After that date they print under `Unapproved`, and the warning reads
`unapproved rules stopped counting after DATE; run hub rules import`.
When a rule has no approval and `rules-adopt-pending` is damaged,
`hub rules` exits 2, and its
line says to ask the user to delete the file and then run
`hub rules import`.

The numbers count the live rules from 1 in the order of `rules.md`.
Unapproved rules take no number. Any change to the list can move them,
so run `hub rules` again before you use a number.

A rule ends at a tag at the end of its line:

- `(until: 2026-11-25)` ends after that day.
- `(until: pr owner/name#39 merged)` ends when `gh` says it merged.
- `(until: card DEMO-KB-007 done)` ends when the card is done or
  dropped.
- `(until: never)` never ends.

A rule with no tag stays live. A rule whose end cannot be checked,
such as when `gh` fails, the pull request closed without a merge, or
the tag is unknown, stays live, and a line
`unchecked, REASON: RULE` follows the count.

`hub rules prune` appends the ended rules to `rules-archive.md`,
rewrites `rules.md` without them, and prints
`moved N ended rules to rules-archive.md; M live rules left`. It
also takes their hashes out of `rules-approved.json`. When that file
is damaged, `prune` exits 2 and moves no rule.
`prune` opens `rules-archive.md` and `rules.md.lock` without following
a link. When one it opens is a link, it exits 1 and moves no rule.

Three commands change a rule, and each asks the user first:

| Command | After the user's yes |
| --- | --- |
| `hub rules add "RULE"` | RULE is appended to `rules.md`. |
| `hub rules change N "RULE"` | Rule N moves to `rules-archive.md` and RULE is appended, so it gets the last number. |
| `hub rules end N` | Rule N moves to `rules-archive.md`. |

RULE is the rule's text as the list shows it, with no leading `- `,
and it may end in a tag:

```sh
hub rules add "keep app logs (until: never)"
```

`hub` writes the `- `. A RULE that starts with `- ` or with a space,
or an empty one, exits 2 and shows the right form.

`change` and `end` look N up in the live rules and first print the
rule it names, as `rule 2 is: keep app logs for a day`. A number with
no live rule exits 2 with the count of live rules. An N that is no
number exits 2 too. A `change` to the text the rule already has exits
2.

The user is asked in the Herdr popup, on the phone, or in a terminal
with `pde-pr-approve`, the user's command for answering. The card
shows the change as whole lines of `rules.md`, and after the yes
exactly those lines are written. [approval](#approval) describes the
card.

Each command waits up to 90 seconds for the answer. It prints one
line that starts with `hub: ` for each exit but 0:

| Exit | What happened | What to do next |
| --- | --- | --- |
| 0 | The user said yes and the change is written. The command prints a line that starts with `approved; `, such as `approved; added 1 line to rules.md`, and after a `change` or `end` a line that says the numbers may have changed. | Nothing. |
| 1 | The approval program is not installed, has no adapter registered for the hub's rules, failed, was stopped, or ended with no result. No answer was read. | Do what the line says, which mostly is to ask the user to run `pde-installer install`. Then run the same command again. |
| 2 | The change was refused and the user was asked nothing. | Fix what the line names, as below. |
| 3 | The user has not answered yet. The change is written as soon as the user says yes. | Run the same command again later to read the answer. If no popup or phone question reached the user, tell them the command the line gives. |
| 4 | The user said no, and no rule changed. | Nothing. Run the command again only when the user asks for the change. |
| 5 | The user said yes, but the write failed and changed no file, such as when `rules.md` changed after the user was asked. | Run `hub rules` to read the rules as they are now. Then run the command with `--retry`, which asks the user again. |
| 6 | The write was cut off, so `rules.md` and `rules-archive.md` may be half changed, and `rules-approved.json` may lack a rule's hash. | Ask the user to check both files by hand. Then run `hub rules import` with no RUN, which asks about each rule with no hash. |

`hub` cannot tell whether a popup or a phone question reached the
user, so the line of exit 3 always gives the command the user answers
with in a terminal, `pde-pr-approve ID`. Never run it yourself, since
only the user answers.

A rerun is the same command, with the same N and RULE, from the same
agent, before the answer to its question is read. A rerun asks nothing
new. It reads the answer to the first question and names the rule it
asked about, also after the first run was killed. When N names another
rule by then, the rerun says so before the answer:

```text
this is the answer to your earlier question about the rule: keep app logs for a day
rule 2 is now another rule: keep app logs for a week
```

After exit 0, 2, 4 or 6, or 4 hours after the question, the same
command asks a new question and looks N up again. So does the same
command from another agent, when `hub` can find each agent's Herdr
name, and one after an exit 5 whose line says the rule is no longer
in `rules.md`. `hub` keeps each question whose answer is not read yet
in `rules-waiting.json` in the run folder.

`--retry` asks the user again about the same lines after exit 5, even
when N names another rule by then. Without it, the same command exits
5 again. `--retry` exits 2 when its rule is no longer in `rules.md`,
and when no earlier question of the command is kept.

A command exits 2 and asks the user nothing when:

- RULE or rule N holds a character outside U+0020 to U+007E, such as
  a tab or a letter outside ASCII, or ends in a space.
- `rules.md` already holds RULE, as a live rule, as one that ended
  and is not pruned yet, or as one with no approval. For one with no
  approval, the line says to run `hub rules import`.
- `rules.md` holds the line of rule N more than once.
- The run folder is no `herdr-hub.*` folder right in `~/.local/state`,
  or its name is over 28 characters or holds a character outside
  U+0020 to U+007E.
- `rules.md`, `rules-archive.md`, `rules.md.lock`,
  `rules-waiting.json`, `rules-approved.json` or `rules-adopt-pending`
  is a link.
- `rules-waiting.json`, `rules-approved.json` or `rules-adopt-pending`
  is damaged.

`hub rules import` is for rules that no `add` of this run wrote. An
approved `add` or `change` records the hash of its new line in
`rules-approved.json`, and an approved `change` or `end` takes the
hash of the old line out.

With no RUN, `hub rules import` asks the user once to approve every
rule that `rules.md` holds with no hash, such as one written by hand.
A rule that ended and is not pruned yet counts too. The card shows
each such line with two spaces before it, and the yes changes no line
of `rules.md`. The yes also removes `rules-adopt-pending`, since the
hashes now keep those rules live. The exits, the rerun and `--retry`
are the ones above.
Exit 0 prints `approved; recorded the approval of N lines of
rules.md`. The command exits 2 and asks nothing when every rule has a
hash, when `rules-approved.json` is damaged, and when one of the rules
is refused as rule N is in the list above.

`hub rules import RUN` copies rules from RUN, an old hub's run folder,
and asks the user nothing. A RUN that is no whole path is read from
the folder the command runs in, not from `--run`. The command takes
each live rule of RUN's `rules.md` whose hash RUN's
`rules-approved.json` holds, appends it to this run's `rules.md` and
records its hash. It prints `copied N rules that the user approved in
RUN; the user was not asked`, then one line for each reason it left
rules out:

| Line | What to do next |
| --- | --- |
| `left out N rules, already held here with an approval` | Nothing. |
| `left out N rules, not approved there` | To keep one, run `hub rules add` with its text, which asks the user. When this run's `rules.md` already holds the line, run `hub rules import` with no RUN. |
| `left out N rules, ended there` | Nothing. |
| `left out N rules, ended or changed by the user in this run` | `rules-archive.md` of this run holds each one. To bring one back, run `hub rules add` with its text. When `rules.md` holds the line again, run `hub rules import` with no RUN. |

A rule that was deleted from this run's `rules.md` by hand is copied
again, since only `rules-archive.md` says that the user took a rule
out. `hub rules import RUN` exits 2 and copies nothing when RUN or the
run folder is one the list above refuses, when `rules-approved.json`
of either is damaged, and with `--retry`.

### approval

`hub approval prepare|run` is the approval adapter of the tool
`hub-rules`, which a registry file names, as
`pdev/docs/reference/adapter-registry.md` says. `hub --help` does not
list it, since no person and no agent types it. `hub rules add`,
`change`, `end` and `import` file their change under that tool with
`request`, the program of pdev, the approval gate. They hand the
change over on standard input, so no request file is left in the run
folder. pdev then starts `hub approval prepare` to check the change
and build the card, asks the user, and starts `hub approval run` once
after a yes. `prepare` checks each input the same, whoever filed it.

pdev sends `prepare` an action and one JSON object with lists of whole
lines, such as `{"add": ["- keep app logs for a day"]}`, and the
folder the change was filed in, which must be the hub's run folder.
The lists must fit the action:

| Action | Lists | The change |
| --- | --- | --- |
| `add-rules` | `add` | Appends each line to `rules.md`. |
| `change-rules` | `remove` and `add` | Moves each `remove` line to `rules-archive.md` and appends each `add` line. |
| `end-rules` | `remove` | Moves each line to `rules-archive.md`. |
| `adopt-rules` | `adopt` | Records the hash of each line and writes no line. Only `hub rules import` files it. |

The object may also hold `ask`, a token that those commands make for
each new question, since `request` answers the same
bytes with a saved result for 4 hours. The token is not on the card,
not in the payload and not written.

`prepare` only reads files. It builds the card the user reads and the
payload that `run` writes from the same lines, and refuses an input it
cannot show whole. pdev then saves nothing and asks nothing.
`prepare` refuses each case that [rules](#rules) lists for exit 2 but
a damaged `rules-waiting.json`, which only those commands read. It
also refuses these, which the `hub rules` commands never send:

- An action not in the table, or lists that do not fit it.
- An input that is not one JSON object, or that holds a key other
  than the three lists and `ask`, one key twice, or a list value that
  is not a list of text.
- A line in any list that does not start with `- `. An empty line and
  a heading are no rules.
- One line listed twice.
- A `remove` or `adopt` line that is not in `rules.md`.

`prepare` resolves every link and `..` in the folder's path. The card
and the payload hold the resolved path, so the card names the folder
that `run` writes to. The path above the run folder's name may hold
any character, such as a character outside ASCII.

The card has the label `Hub`, the action in words, such as
`add rules`, and the place `FOLDER/rules.md`, where FOLDER is the run
folder's name. Its full text starts with `rules.md in DIR`, the run
folder's whole path. Then it shows the change as a diff with each line
whole: `-` before a removed line, `+` before an added line and two
spaces before an adopted line.

The popup's preview shows the same diff in rows of at most 37
characters. A row that goes on with the line of the row above starts
with `.. `. The preview holds three rows. When the diff needs more,
the third row reads `(N more rows; v shows all)`.

One line of at most 37 characters is the card's subject and is asked
on the phone. Any other change has a count as its subject, such as
`2 new lines`, and is answered in the Herdr popup or a terminal.

`run` repeats every check of `prepare` and then writes only the
payload. It replies with a line that names the action, one of
`approved; added N lines to rules.md`,
`approved; replaced N lines in rules.md`,
`approved; moved N lines to rules-archive.md` and
`approved; recorded the approval of N lines of rules.md`. After its
write it records the hash of each `add` and `adopt` line in
`rules-approved.json` and takes the hash of each `remove` line out.
It writes nothing, and
replies with a nonzero `exit` and `unchanged`, when:

- `prepare` would refuse the action, the form of a line, the folder
  or one of the five files. The reason is the one `prepare` gives.
- The folder's resolved path is not the one the payload holds. The
  reason names both paths.
- `rules.md` lacks a `remove` or `adopt` line, holds one more than
  once, or already holds an `add` line. The reason is
  `rules.md changed after the user was asked; ask again`.
- The payload is not one that `prepare` returned, such as a list.
- `rules-approved.json` is damaged.

`run` follows no symbolic link at `rules-archive.md`, at
`rules.md.lock` or at the temporary file it writes `rules.md` through.
A link put at the first two after the checks stops the run.

Both steps exit 0 with one JSON reply on standard output. They exit 2
with no reply when the call on standard input is not the JSON pdev
sends or its `protocol` is not 1.
`pdev/docs/reference/request-command.md` lists the fields of each call
and reply.

### brief

`hub brief [--run DIR]` prints what waits on the user. The first line
is `board active 5 of 16, in-review 19 of 12; 2 questions`, or
`board: REASON`. Then come one line per pending request of any tool,
oldest first, such as `approval A0016cd 1h12m left merge #515, demo/app`,
then `reviews.md` and one section per open question, or
`Nothing waits on the user.` It reads no session wait, which only
`hub waiting` prints. The text after the time left comes from
the `card` object in the request's file, as `hub requests` shows it.
A pending request does not show
once it expires, four hours after its last change. Nor does a request
in state `needs a newer hub` or `unknown version`, which
[requests](#requests) explains. A line
`requests: 2 files need a newer hub` counts the files in state
`needs a newer hub` that changed in the last four hours. Update `hub`
to read them. A
question's section starts
`Question KEY Q3, asked 2026-11-25: TITLE`, where Q3 is the card
number, or `undated` in place of the date, then its lines as `hub ask` saved them. Right
under the title, a `Check first: the user wrote in NAME TIME` line
names each session on the card where someone typed a message on or
after the day the question was asked, other than `hub send` messages,
watch prods, their older `From the hub` and `Your context is about`
forms, and the session's first prompt. NAME is the Herdr name,
or the session ID when Herdr does not list it. When
`card` cannot list the questions, the board line ends
`questions unread`, a `questions: REASON` section follows, and the
brief never says that nothing waits.
A pick is an Open Questions item with a `Pick:` line right under its
title, which names the choice its work goes on with. A `Pick:` line
that names no choice's label leaves the item a question. A pick gets no
section unless its item has a `Held:` line too, since its work goes on
without the user. `hub picks` shows the picks that have no section.
When cards are blocked, the board line is followed by
`blocked 2, oldest 8 days`, and the brief ends with a list
the user need not act on:

```text
Blocked (no action needed)
- DEMO-KB-003, 8 days
  Retry failed uploads
  platform team's review
```

### waiting

`hub waiting [--run DIR] [--json] [--set-count N]` prints everything
that waits on the user, each wait once. The user reads it at the end
of every hub message. It prints the wait list that `hub board --json`
gives as `waits`. The first line counts the waits by kind, as in
`5 wait on you: 1 approval, 2 questions, 2 tabs.`, and it counts held
questions too. With no wait it reads `Nothing waits on you.` The waits
follow in the list's order. Faults come first, then approvals, then
every wait older than a day, the oldest first. The rest follow by
kind, which is questions, tabs, cards and reviews, the oldest first
within a kind.

A question prints as a block. An open question is an
item under Open Questions on a todo, active, in-review or blocked
card; draft, done and dropped cards are never listed. A session
question, which `hub ask --session` saved for a session, is open
until `hub answer` ends it. New questions take numbers oldest first, by the day
asked, then card key and card number, with undated items last. New
session questions come after them, in the order they were saved.
Each starts `**Q3. TITLE (KEY, asked 2026-11-25)**`, or
`undated` in place of `asked DATE`, then its lines as `hub ask` saved
them. A `Reply like `Q3A`.` line, with the first question's
number, follows the last wait. A session question names its session in place
of KEY, as in `**Q4. TITLE (docs-fix, asked 2026-12-24)**`, or
`(docs-fix, session gone, asked 2026-12-24)` once its session is
gone.

Every other wait prints as one line:

- A fault, such as `!   hub watcher stopped (hub watch start)`, with
  the command that fixes it in the brackets.
- An approval, such as `apv A1c57b6 pde #165 merge (3h12m left) /q`.
- A session that waits in its tab, such as
  `tab docs-fix: review the plan (go docs-fix, 3h)`. A flag wait
  shows the reason `hub flag --why` saved and how long ago, as `3h`,
  `40m` or `2d`. A blocked session with no flag wait shows the newest
  line of its pane, or `blocked, waits for you in its tab` when that
  cannot be read. A session whose card has an open question has no
  line, since the question covers it.
- A card whose next step is the user's, such as a stalled one, as
  `card DEMO-12: TITLE (DETAIL)`.
- A pull request to review, such as `rev DEMO-12 review PR #498`.

A flag wait saved more than a day ago starts with `! `. A gone session's line
ends `(session gone)` in place of `(go NAME)`. A session is gone when
Herdr lists no session of that name and none is parked under it. When
Herdr cannot list the sessions, a session counts as gone only if the
last mark pass saved it as gone. A session whose
parked record cannot be opened does not count as gone either; one
whose record does not parse does. A flag wait stays listed after its
tab closes, until `hub unflag` ends it.

Session waits are read from
`~/.local/state/pde/hub/session-waits.json`, one file for every hub
on this PC, so a wait that one hub saved prints in the next.

When the board cannot be read, as when Herdr cannot list the
sessions, the list holds only the questions and the saved session
waits. One `Sessions could not be read:` line then follows the
`You are away` line. The question numbers and the `Reply like` line
cover questions only, and the sidebar count covers every wait.

- The number is a question number, Q1 to Q9, kept in
  `~/.local/state/pde/questions.json`, so every hub on this PC shows
  the same one. Numbers start again at Q1 only once no numbered
  question waits, so a reply to an older message still names one
  question. `--run` is accepted and not used.
- Past Q9, a `Held: N questions, shown once Q1 to Q9 are answered.`
  line above `Reply like` counts the rest. A held session question
  has no number to answer by, so a line under it gives its wait ID,
  as `- sq:12 (docs-fix) TITLE`, for `hub answer --wait`.
- A pick, an item with a `Pick:` line right under its title, goes on
  without the user, so it is not listed. One line after the waits
  counts the picks, such as `2 picks went ahead without you.`, and
  `hub picks` lists them.
- A held pick is a pick whose card item has a `Held:` line of its own,
  which names the parts of its work that wait for the user. A
  `card edit` or a hand edit puts that line on a pick. A
  held pick is listed as a question, with its `Pick:` and
  `Held:` lines printed as one line,
  `Went ahead on A. Waits for you: PARTS.`
- A question asked with `hub ask --wait REASON` has a `Held:` line and
  no `Pick:` line. It is listed as a question, with that line printed
  as `Waits for you: REASON.` `hub board --json` puts the same line
  first in the question's `text`.
- When `questions.json` cannot be locked, read or written, it prints
  only `Question numbers could not be saved: REASON`.
- It labels the front hub's sidebar row `hub busy, N for you` or
  `hub free, N for you`, where N is the first line's number, or plain
  `hub busy` and `hub free` when nothing waits. When that fails, a last line starts
  `Sidebar count not set:`.
- While the user is away, the row reads `hub free, away, 2 for you`,
  and a line after the waits and the picks line reads
  `You are away since 17:51. Say "back" when you are back.`
- When `card` cannot list the questions, it prints only
  `Questions could not be read: REASON` and changes nothing.
- When `session-waits.json` cannot be read, it prints only
  `Session waits could not be read: REASON` and gives no question
  numbers.
- With `--set-count N` it labels only the sidebar row, with N and,
  while the user is away, the word `away`. It reads
  no card, gives no question numbers and prints nothing, or one
  `Sidebar count not set:` line. regent runs it after each board read.
- With `--json` it prints the same list as one JSON line,
  `{"waiting_count":N,"waits":[...]}`, with the fields that
  `hub board --json` gives each wait. It gives the question numbers
  and sets the sidebar count as it does without `--json`.

### ask

`hub ask KEY FILE` puts the question in FILE on card KEY. It adds the
question as one item at the end of the card's Open Questions, where
`card` gives it the next card number and today's date, so `hub brief`,
`hub waiting` and `hub board` show it. A card can hold several open
questions. Prints `KEY asks 'TITLE'`. FILE starts with `## TITLE`,
then the question, two or more `- ` choices, a `Recommended:` line,
an `If no reply:` line and an optional `Depends on:` line, as
herdr-hub's Questions for the user shows.

While the user is away, `hub ask KEY FILE` makes the question a pick
when the `Recommended:` line starts with a choice's label, in its
exact letter case, followed by `,`, `.`, `:`, `)` or the line's end.
It adds a `Pick: A` line right under the title, where A is that
label. The work goes on with A until the user answers. The printed
line ends `, and goes on with pick A`, and two more lines read
`The user is away, so the work goes` and
`on with A until the user answers.` Each added line fits a 37-column
phone card. When the `Recommended:` line names no single choice, the
question waits, and the two lines read
`The user is away, but this waits.` and
`Recommended: names no single choice.`

`hub ask --wait REASON KEY FILE` keeps the question waiting while the
user is away, for a question the user must decide. REASON is one of
`merge`, `approval`, `delete`, `secret`, `data-shape` or `rule`, and
the last line names it, such as `it asks about a merge.` after
`The user is away, but this waits, as`. Here or away, it adds a
`Held: REASON` line right under the title, such as `Held: merge`. The
line keeps the reason on the card, so `hub away` never lists the
question and `hub picks add` refuses it.

`hub ask --pick KEY FILE` makes the question a pick while the user is
here too, but only for a card on a live auto run. A run is live while
Herdr lists its hub, and its cards stand under `## Run` in its
`approved.md`. With `--pick`, no second line is printed.

`hub ask --session NAME FILE` saves the question in FILE as a session
question of the session NAME, for a question no card can hold. FILE
has the same form as for a card. Prints
`NAME asks 'TITLE' (wait sq:7)`, where `sq:7` is the wait's ID. The
question is kept in `~/.local/state/pde/hub/session-waits.json`, and
`hub waiting` lists it in every hub on this PC until `hub answer`
ends it. It then sets the marks as `hub flag` does, so a worker that
asks is marked "needs you" until its question ends. When that fails,
a last line starts `Marks not synced:` and the command still exits 0.

- Exits 3 with `the question must start with a ## title line`, with
  `question 'TITLE': PROBLEMS` when FILE lacks the question, two or
  more `- ` choices, `Recommended:` or `If no reply:`, and with
  `KEY is in STAGE; the hub lists questions only on todo, active,
  in-review or blocked cards` for a draft, done or dropped card, and
  with `KEY already asks 'TITLE' as QN` when an open question on the
  card has the same title. None writes to the card.
- Exits 3 with `question 'TITLE': has a Pick: or Held: line; remove
  it and pass --pick to make a pick` when FILE has a `Pick:` or
  `Held:` line.
- With `--pick`, exits 3 with `question 'TITLE': the Recommended: line
  names no single choice, so it cannot be a pick; ask it without
  --pick` unless the `Recommended:` line starts with a choice's label
  as above.
- Exits 2 with both `--pick` and `--wait`.
- Exits 3 with `The user is here: ask a plain question. Picks are for
  auto runs and for while the user is away.` when KEY, with --pick, is
  a card on no live auto run while the user is here. An `away.json`
  that cannot be read counts as here. With --pick while the user is
  here, it exits 1 when Herdr cannot list the agents, or when the runs
  folder or a run's `approved.md` cannot be read. A run whose
  `events.jsonl` cannot be read counts as not live. Neither exit
  writes to the card.
- With `--session`, FILE is checked as for a card, and no stage is
  checked. A FILE that lacks a part exits 3 with
  `question lacks choices or a recommendation: PROBLEMS`, which
  names each missing part as for a card. Exits 3 with
  `no such session: NAME` when Herdr lists no session NAME, and with
  `NAME already asks 'TITLE' as sq:7` when the session has an open
  question with the same title. Exits 2 with `--pick`, and with
  `hub ask takes KEY FILE, or --session NAME FILE` when a KEY is
  given too. Exits 1 when Herdr cannot list its sessions, or when
  `session-waits.json` cannot be read or written. A file that cannot
  be read is never replaced. None saves a question.

### answer

`hub answer Q2 ANSWER` records the user's reply to question number
Q2 on the card that holds it, the same way `hub answer KEY N ANSWER`
does, and prints the echo, such as
`Q2 (DEMO-102) Old logs: delete them? -> A: delete them each night`.
A bare choice label, such as `A`, shows with its choice's text.

- Exits 3, changing nothing, when no question holds that number, or
  its card or `session-waits.json` no longer has it open under the
  title the user saw.
- When Q2 is a session question, it ends the wait as
  `hub answer --wait` does, and the echo names the session in place
  of a card, such as
  `Q2 (docs-fix) Deploy tonight? -> A: Deploy from the branch.`

`hub answer P2 ANSWER` does the same for pick number P2 from
`hub picks`. When the item is a pick, the echo of a Q or P answer
ends with how the answer compares to it, so the hub sees whether the
work must change. The ending is `(same as the pick)`,
`(differs from the pick, A)` for another choice, or
`(the pick was A)` for any other answer, such as `B, but test first`.

- Exits 3, changing nothing, when no pick holds P2, its card no longer
  has it open, or the item now waits on the user, as a question or a
  held pick. A held pick is answered by the Q number `hub waiting`
  shows.

`hub answer KEY N ANSWER` adds card number N of card KEY to its
Decisions as `Q3 asked 2026-11-25: TITLE`, or `Q3: TITLE` for an
undated item, then its lines and `Answer: ANSWER` last. Then it
removes item QN from Open Questions. N is `3`, `Q3` or `q3`. Prints
`KEY Q3 answered 'TITLE': ANSWER`.

- Exits 3, changing nothing, with
  `the answer must be one line of text` when ANSWER is empty or has a
  line break, and with `KEY has no open question QN`.
- Needs no Herdr pane: `card` logs the removal from Open Questions
  by `hub`.
- When the second read or the removal fails, or QN changed since the
  hub read the card, the error says the answer was added, and the
  question stays open. A hand edit can give a hand-typed item a new
  number, so find its number with `card show KEY`, then run
  `card edit KEY "Open Questions" Q4 --remove` with its number in
  place of `Q4`. Never run `hub answer` for it again, since that adds
  a second answer.

`hub answer --wait ID ANSWER` answers the session question with the
wait ID that `hub ask --session` printed, such as `sq:7`. It adds the
answer to the log `session-waits-log.jsonl`, beside
`session-waits.json`, and then removes the wait, so no answer is lost
when the second step fails. Prints
`sq:7 (docs-fix) Deploy tonight? -> A`.
`hub answer --wait ID --drop REASON` ends the question with no
answer, logs REASON, and prints the same line ending
`dropped: REASON` in place of `-> A`.

- It needs no Herdr to end the question, so it works once the
  session is gone. It sends the session nothing. It then sets the
  marks as `hub flag` does, so the session's mark goes when nothing
  else of it waits. When that fails, a last line starts
  `Marks not synced:` and the command still exits 0.
- Exits 3, changing nothing, with
  `ID is not a session question; end a flag with hub unflag <name> --why`
  for an ID that does not start with `sq:`, with
  `no session question ID waits; run hub waiting for the open ones`
  when no wait has the ID, and with
  `the answer must be one line of text` or
  `the drop reason must be one line of text` when it is blank or has
  a line break.
- Exits 2 with `hub answer --wait ID takes ANSWER, or --drop REASON`
  when both or neither is given.

### picks

A pick is an Open Questions item with a `Pick:` line right under its
title, which names the choice its work goes on with.
`hub picks` prints the picks that went ahead without the user. The
first line counts them, such as `2 picks went ahead without you.`
Each pick follows as `**P1. TITLE (KEY, asked 2026-12-14)**`, a
`Went ahead on A.` line and its question. A
``Reply like `P1B` to change one, or `P1A` to keep it.`` line ends
the list. With no pick it prints only
`No pick went ahead without you.` A held pick is left out, since
`hub waiting` lists it.

- The numbers P1 to P9 are kept in `~/.local/state/pde/picks.json`,
  as `hub waiting` keeps Q numbers. Past P9, a
  `Not shown: N picks, shown once P1 to P9 are answered.` line counts
  the rest.
- When a hub changed a pick, its line reads
  `Went ahead on B. A hub changed the pick from A.`
- When the cards cannot be read, it prints only
  `Picks could not be read: REASON`. When `picks.json` cannot be
  locked, read or written, it prints only
  `Pick numbers could not be saved: REASON`.

`hub picks add KEY Q3` turns open question Q3 into a pick with the
label its `Recommended:` line starts with, and prints
`KEY Q3 'TITLE' goes on with pick A`. It exits 3, changing nothing,
when the card has no open Q3, the item has a `Pick:` line already, or
the `Recommended:` line names no single choice. It also exits 3 with
`KEY Q3 waits for the user: REASON. It cannot be a pick.` when the
item has a `Held:` line, as `hub ask --wait` adds. While the user is here
it follows the rule of `hub ask --pick`: only a card on a live auto
run takes a pick.

`hub picks change KEY Q3 B REASON` adds `Pick: B` right under the
title of pick Q3, then the Log note
`pick-changed: Q3 from A to B by NAME: REASON`, where NAME is the
caller's Herdr name. The old `Pick: A` line stays below the new one,
and the first `Pick:` line is the pick. It prints
`KEY Q3 'TITLE' now goes on with pick B, changed from A`.

- Exits 3, changing nothing, outside a named Herdr pane, or when
  REASON is empty or has a line break. It does the same when the card
  has no open Q3, Q3 is no pick, B is the pick already, or B is no
  choice's exact label.
- Exits 3, changing nothing, with `KEY is on no live auto run's list:
  only an auto hub changes a pick.` when no run whose hub Herdr lists
  has KEY under `## Run` in its `approved.md`. This holds whether the
  user is here or away. Exits 1 when Herdr cannot list the agents, or
  when the runs folder or a run's `approved.md` cannot be read.
- Exits 1 when the `Pick:` line was added and the Log note failed.

### away

`hub away` saves that the user is away in
`~/.local/state/pde/away.json`, which every hub on this PC reads, and
prints `Away since 17:51.` A hub runs it only on the user's word.
When the user is away already, it prints `Already away since 17:51.`
and keeps the first time.

- When `away.json` cannot be read, it replaces the file and adds
  `away.json could not be read and was replaced; its earlier periods
  are lost.`
- It then lists each open question that `hub picks add` can turn into
  a pick: a question with no `Held:` line whose `Recommended:` line
  names one choice. The list starts `Questions that can go on as
  picks:`, has one line per question, such as
  `- DEMO-KB-007 Q3 Deploy tonight? (pick A)`, and ends with two
  lines, `For each one that need not wait, run` and
  `hub picks add KEY Q<n>.` With no such
  question it prints no list. When the cards cannot be read, it
  prints `Open questions could not be read: REASON` and still exits 0.
- It labels the sidebar row of the first front hub, the hub the
  "go to" list shows first, with the word `away`, as `hub waiting`
  does. A flagged first front hub then reads `needs you, away`. When
  the label write fails, a last line starts `Sidebar not set:`, and
  it still exits 0.
- Exits 1 when `away.json` cannot be written.

### back

`hub back` ends the away period and saves it in `away.json`, which
keeps the 60 newest ended periods. It prints what `hub picks` prints,
so the user reads what went ahead without them. A hub runs it only on
the user's word. It takes the word `away` off the first front hub's
sidebar row, with a last `Sidebar not set:` line when that fails.

- While the user is here, or when `away.json` cannot be read, it
  prints `The user is here.` and writes nothing.
- Exits 1 when `away.json` cannot be written.

### typed

`hub typed --since TIME` prints each message the user typed in any
top-level OpenCode or Pi session on this PC at or after TIME, oldest
first, one line each, as local time, session ID and text. A Pi
session's ID is the path of its session file:

```text
2026-12-16 09:14 ses_0a1b2c3d4e5f keep the old logs
2026-12-16 11:02 ses_9f8e7d6c5b4a Q2A
```

A message's line breaks print as spaces. Subagent sessions are left
out, since their parent agent types their later prompts. Hub and
watch messages, their older `From the hub` and `Your context is
about` forms, and each session's first prompt are left out too, by
the same rule as `hub brief`'s `Check first` line. With no message
it prints only `The user typed nothing since 2026-12-16 00:00.`

- TIME is a local date, which means its midnight, such as
  `2026-12-16`, or a local date and time, such as `2026-12-16T09:00`
  or `2026-12-16 09:00`, the form each line starts with.
- Exits 2 when TIME is neither, and 1 when the OpenCode database or
  Pi's sessions folder cannot be read.
- Pi's sessions come from `~/.pi/agent/sessions`, and a session file
  not changed since TIME is skipped. Sessions on another PC are not
  read.

### week

`hub week [--send]` prints three numbers for last week, Monday to
Sunday in local time, each beside the user's own baseline when one
is set:

```text
Median of 3 active days:
30 messages a day (base 100)
40% of half-hours active (base 50%)
Longest gap 111 min (base 60)
```

- An active day has 20 or more of the messages `hub typed` prints.
  Each number is the median over last week's active days.
- The half-hours run from a day's first message to its last, and the
  share counts those that hold a message.
- The longest gap is the longest time from one message to the next
  on one active day.
- With no active day it prints only `No active day last week.`
- The baselines come from `$XDG_CONFIG_HOME/hub/week-baselines`,
  else `~/.config/hub/week-baselines`. The installer does not write
  this file, and without it the lines have no `(base ...)` part. It
  holds three lines of whole numbers, and may hold blank lines and
  lines that start with `#`:

  ```text
  messages = 100
  half_hours = 50
  gap_minutes = 60
  ```

- `--send` also sends the lines to the phone with `moshi-hook
  notify`, titled `Your messages last week`. The `hub-week.timer`
  user unit runs `hub week --send` on Mondays at 09:00, and at the
  next start after a missed Monday. A failed run tries again 10
  minutes later, and the unit gives up after 3 runs within an hour.
  A run can fail after the phone got the notice, so the phone can
  get it up to 3 times.
- Exits 1 when the OpenCode database cannot be read, or when the
  baselines file cannot be read or has a wrong line. The error names
  the file and line, and nothing is sent. A missing database counts
  as no messages: it sends `No active day last week.` and exits 0.
  Exits 3 when the phone notice was not sent.
- Pi messages are not counted yet, and it reads only the sessions
  stored where it runs.

### transcript

`hub transcript [--session ID [--program NAME]]` prints one line of
JSON with a session's messages, which `session-review`'s scripts
read. ID is an OpenCode session ID or the path of a Pi session file,
which may be relative. NAME, `opencode` or `pi`, names the program
when the ID's shape cannot tell it. Without NAME, such an ID exits 2
with `hub knows no program whose session IDs look like ID; pass
--program`. Without `--session` it reads the
session it runs in: from `OPENCODE_SESSION_ID` or `PI_SESSION_FILE`,
else from Herdr's record of the `HERDR_PANE_ID` pane, since Pi sets
no variable for the commands its tools run.

```json
{"program":"pi","session":"/srv/demo/.pi/agent/sessions/--srv-demo--/2026-12-16T09-00-00-000Z_0a1b.jsonl","context_tokens":41200,"title":"demo-hub","entries":[...],"subagents":[]}
```

- `entries` holds each user message, reply and compaction in the
  order the program saved them. A reply has its provider, model,
  tokens and tool calls, each call with its input, its output and
  `is_error`. A failed call's output is its error message.
- `subagents` holds each OpenCode subagent with its replies' models
  and tokens. hub reads no Pi subagents.
- `context_tokens` is the context by the program's own count, as
  `hub status` shows it.
- Exits 3 when no session is named and none is found, and 1 when the
  named session is not on this machine or the program's data cannot
  be read.

### usage

`hub usage --date DATE` prints one line of JSON for each model step
saved on DATE, a local day, in every OpenCode and Pi session on this
PC, oldest first. `session-review`'s day review reads it.

```json
{"program":"opencode","session":"ses_0a1b","title":"Fix login","at_ms":1797440400000,"provider":"claude-code","model":"claude-opus-5-5","tokens":{"input":3,"output":20,"reasoning":5,"cache_read":900,"cache_write":40}}
```

- `program` is `opencode` or `pi`, and `at_ms` is the step's time in
  milliseconds since 1970.
- `tokens.input` leaves out cache reads, which `cache_read` counts.
  Pi counts reasoning in `output`, so its `reasoning` is 0.
- A provider or model the program did not save is `?`, and a title
  it did not save is `null`.
- A forked session's copies of its parent's steps are left out, so
  each step counts once.
- A Pi session file not changed since that day is skipped.
- hub keeps nothing. It reads each program's own data, so a day is
  there only as long as the program keeps it.
- Exits 2 when DATE is not a date such as `2026-12-16`.

### requests

`hub requests [--json]` reads every approval request file and
prints one row per request, newest change first: each live session's
requests changed in the last day, and every open request whatever
its session. SESSION is `-` when no live session filed it, and AGE
counts from the last change.

```text
REF      SESSION           STATE    AGE    SUMMARY
Aaa0004  demo-008-impl     pending  5m     merge #20, demo/app
Aaa0002  demo-007-impl     expired  5h00m  Tracker: close issue #12, PROJ project
```

STATE is the file's `state`, or `expired` for a pending or approved
request four hours after its last change, when it can no longer
run. A file whose version is a whole number larger than the one this
hub knows shows `needs a newer hub`, at any age. A newer pdev wrote it
and may still answer or run it. The hub cannot tell whether it waits,
so it never counts the file as open. `hub clean` keeps the session
that filed it for four hours after the file's last change, with the
reason `request needs a newer hub`. Update `hub` to read its state.
A file with no version, or with any other version, shows
`unknown version`. No pdev answers or runs such a file, and the hub
never counts it as open. `hub clean` keeps the session that filed it
for only an hour after the file's last change, as it does for a
request that ran. SUMMARY comes from the
`card` object every tool saves in its
request file: the tool's label when the card has one, the action and
its target, then the place. A card with a label and no action shows
`Tracker, PROJ project`. It is `-` for a file with no card or an
empty one. `--json` gives it under the `summary` key. Only `pending`
waits on the user. A `running` request
that old is a run that died; it shows only as a live session's
request. With no rows it prints
`No requests from live sessions in the last day.` A last line
`requests: N files did not parse` names unreadable files.

### handoff

`hub handoff [--run DIR] [--harness opencode|regent] NAME FILE`
starts the next hub, named NAME, in a new tab with `HUB_RUN` set,
and gives it FILE to follow. Run it in the hub's own pane.
`--harness opencode` starts OpenCode on the last `--model '...'`
in a live rule of `rules.md`. `--harness regent` starts Pi through
`regent` on the last `--regent-model '...'` in a live rule, such as
`--regent-model 'claude-bridge/claude-sonnet-5-5#medium'`, where the
part after `#` is Pi's thinking level. Without `--harness`, the next
hub runs in the program this hub runs in. Prints:

```text
started NAME on MODEL; its first reply ran at EFFORT
review handoff PATH
```

The first line depends on the next hub. When it is a regent hub, the
line reads `started NAME in regent on MODEL; ...`. The second line
reads `no session review: hub cannot read this hub's session` when
this hub runs in a program hub cannot read, such as Claude Code.

The next hub's session title is NAME and then the heading of FILE,
and a review session's title comes from its review handoff the same
way, as [launch](#launch) says for a worker with no card.

- Exits 3 before it starts anything when no live rule names a model
  for the harness, the `--regent-model` line names no thinking level,
  FILE does not exist, or it runs outside the hub's pane. When only an
  unapproved rule names the model, the line says to run `hub rules import`.
- Exits 3 before it starts anything with `pi does not list the model
  MODEL; run hub rules add with a --regent-model rule that names a model pi lists`, or with
  `regent: FILE is missing; run pde-installer install` when the
  regent copy or the Claude bridge is missing.
- Exits 1 before it starts anything when `regent --pi-args` or
  `pi --list-models` fails for another reason.
- Exits 3 with `started NAME, but REASON` when a step after the start
  failed. Do not run it again, since the next hub already runs.
- While the user is away, FILE gains a `## The user is away` section,
  which gives the time with its date and says to run `hub back` only
  on the user's word.
- Adds `warning: N live rules, over 40; run hub rules prune and ask
  the user which to end` when `hub rules` would count more than 40.

### adopt

`hub adopt [--run DIR] OLD` takes over OLD, an older hub of the run
that no `handoff` named, or an auto run's hub, such as `auto-hub-2`,
once its run is over. It writes OLD's review handoff and records a
handoff, so `clean` closes OLD once it is idle. For an auto hub, the
handoff also names its run, the one `~/.local/state/herdr-hub.*`
folder whose event log names OLD as its hub. When none or more than
one does, it names no run, and `clean` closes only OLD's tab. Run it
in the hub's own pane. Prints `adopted OLD; hub clean closes its tab
once it is idle, then hub next --start-reviews starts review-OLD`.
When hub cannot read OLD's session, it writes no review handoff and
prints `adopted OLD; hub clean closes its tab once it is idle`, then
`no session review: hub cannot read this hub's session`.

- Exits 3 with `OLD is not an auto hub or an older hub left without
  hub handoff`.
- Exits 3 with `OLD has sent no end brief to this run folder yet`
  for an auto hub with no `report-OLD` file, read or unread, in the
  run folder.

`hub adopt [--run DIR] NAME`, for a NAME that is not a hub, records
NAME as a worker of the run, so the watch watches it. Run it for a
worker that `launch` did not start. A report NAME wrote before the
adopt still counts. Prints `adopted worker NAME; hub watch watches it
now`.

`handoff` and `adopt` also move the hubs to the top of the sidebar,
as `gather` does. When that fails, they add
`could not put the hubs on top: REASON; hub gather tries again`.

### start

`hub start [--run DIR] KEY [--role impl|plan] [--model MODEL]
[--dry-run] [--json]` starts the worker of the todo card KEY with no
handoff written by hand. It writes the handoff from the card's title,
Context, Acceptance Criteria, Decisions and linked plans, and from
the row of the card's project in `hub-projects.toml`. The handoff
goes to `~/.local/state/pde/handoffs/YYYYMMDD-<key>-<role>.md`, and
the same card and row always give the same text. The rest is what
`launch` does, with the worker named after the key and the role, such
as `demo-007-impl`, in the folder the row's `repo` names. Prints
`wrote PATH` for the handoff, then the lines of `launch`.

`--role impl`, the default, tells the worker to build the card and
open its pull request. `--role plan` tells it to write the card's
plan and build nothing. The model comes from `pde_route.py`, the
script of the `model-routing` skill, which is asked for the job kind
`orchestrator` for `impl` and `plan-write` for `plan`. `--model MODEL`
skips the script.

`--dry-run` prints the handoff. It moves no card, writes no handoff,
starts no worker and runs no routing script. With `--json` it prints
one line instead, such as `{"handoff":"PATH","model":"MODEL"}`, and
`--json` alone is a usage mistake. `--dry-run --json` asks the
routing script unless `--model` gives the model. The script logs its
pick and sends the model a one-line job, so it can take a minute. A
dry run still finds the run folder.

It exits 3 before it moves the card or starts a worker, with the
first of these lines that fits:

- `no card KEY` when `card list` holds no such card.
- `KEY not todo (STAGE): only a todo card starts`.
- `KEY no criteria: add a checkbox under Acceptance Criteria`.
- `KEY waits on DEP: finish DEP or take it out of depends_on` when
  DEP, an entry of its `depends_on`, is a card that is not done or
  was dropped, or names no card.
- `KEY paused; handoff PATH: start it from that handoff with hub launch`
  when the newest `paused; handoff PATH` line in the card's Log, in
  any letter case, has no later move to `active`.
- `KEY project not mapped: add [project.NAME] to FILE` when the
  projects file has no row for the card's project.
- `KEY handoff exists: move PATH away or start with hub launch` when
  a file at the handoff's path holds other text, such as a handoff
  written by hand. A start never replaces a file, and it keeps one
  that already holds the same text. A dry run does not look for the
  file.

It also exits 3 for a key too long for a worker's name. It exits 1
with `FILE: REASON` when the projects file does not parse or the
row's `repo` is not an existing folder, and with `SCRIPT: REASON`
when the routing script fails.

Once the handoff is written, it fails as `launch` does, and the
handoff file stays. `launch` refuses before the move when a live
agent already has the worker's name (exit 3), and when `card`
refuses the move to active, such as past the active limit (exit 1).
Nothing else changed then, so run `start` again once the cause is
gone. If the card changed meanwhile, a start on the same day gets
the `handoff exists` line above.

A failure after the move begins
`wrote PATH for MODEL, moved KEY to active, but REASON`. PATH is the
handoff and MODEL the model the worker was to run on. The card is
active now, so a second `start` is refused with `not todo`. Finish
the start with `launch` instead, from the folder the row's `repo`
names, since `launch` opens the worker in the current folder:

```sh
cd /srv/demo
hub launch demo-007-impl PATH --model MODEL
```

A failure after the worker started begins
`wrote PATH for MODEL, started NAME` and lists each later step that
finished, so the hub does the rest by hand, as `launch` says.

`~/.config/pde/hub-projects.toml` has one row for each project, a
table named `[project.NAME]`, where NAME is the `project` field of
the project's cards. A NAME that holds anything but ASCII letters,
digits, `_` and `-` goes in double quotes, such as
`[project."Dev Env"]`, and the `project not mapped` line prints it
that way. The user writes the file, and no command changes it. A
missing file maps no project.

```toml
[project.Demo]
repo = "/srv/demo"
default_branch = "main"
extra_instructions = "Run make check before each commit."
goals = ["/srv/demo-docs/roadmap.md"]
```

- `repo`: the folder the worker opens in. It must be the absolute
  path of a folder that exists. `~/Projects/demo` exits 1 with
  `[project.Demo] repo must be an absolute path`, and a path that is
  no folder with `[project.Demo] repo PATH is not a folder`. A dry
  run checks both too.
- `default_branch`: the branch a pull request targets.
- `extra_instructions`: text that the handoff of each of the
  project's cards holds.
- `goals`: the project's design docs and roadmaps, which the handoff
  lists.

Only `repo` is required. An unknown field fails the whole file, for
every project.

### launch

`hub launch [--run DIR] NAME HANDOFF --model MODEL [--workspace LABEL]`
starts a worker named NAME on MODEL in the current folder, prompts it
to read HANDOFF, and records the start. A card key at the start of
NAME, such as `demo-007-impl`, makes it that card's worker when
`card list` holds that card. A name such as `merge-553` whose key no
card has starts work with no card, with a warning line. The
worker opens in a new tab of the workspace whose label starts with
the key, else in a new workspace such as `demo-007 impl`. Work
with no card opens in the hub's workspace, so run it in the hub's
own pane. `--workspace LABEL` opens it in that workspace, and makes
the workspace if none has that label. A todo card moves to active
first, so `card` checks the active limit before anything starts. After
the start, the run's log records the worker, so the watch watches it.
The card gets a `Handoff PATH` note and the worker's session, and
`notes.md` gets a line. Prints:

```text
started NAME (PANE) on MODEL
new workspace LABEL
card list shows no KEY, so no card is linked
```

The second line comes only when it made a workspace, and the third
only when NAME holds a key that no card has.

The worker's session gets a title, which its program's session list
shows and searches. The title is NAME and then the card's title, as
in `demo-007-impl Retry failed uploads`. Work with no card takes the
first `# ` heading of HANDOFF instead, without a leading `Handoff:`.
The words after NAME end at the last whole word within 48
characters, and a HANDOFF with no heading gives NAME alone. So typing
NAME into the session search of OpenCode or Pi finds the session.
OpenCode takes the title as `--title` of PDE's `opencode` launcher,
and Pi as `--name`.

- Exits 3 before it changes anything when HANDOFF does not exist, a
  live agent is named NAME, or work with no card runs outside the
  hub's pane.
- Exits 1 with `card`'s message, and changes nothing, when `card`
  refuses the move to active, such as past the active limit.
- A failure after the move begins `moved KEY to active, but REASON`.
  One after the start begins `started NAME` and lists each later step
  that finished, such as `started NAME, sent the handoff prompt,
  added the card note, but REASON`, so the hub does the rest by hand.
  Running it again after a start refuses, since NAME already runs.

`hub launch [--run DIR] NAME HANDOFF --successor` is how a worker
starts its own successor when `hub watch` asks it to hand off. NAME
opens in a new tab of the caller's workspace, on the model and effort
of the caller's newest reply, and the caller's "needs you" mark goes.
The caller is the agent whose session runs the command, found by
`OPENCODE_SESSION_ID`, else by Pi's `PI_SESSION_FILE`. The card steps
and `notes.md` line are the same. The watch stops watching the
caller, since NAME owes its report now. `--successor` takes no
`--model` or `--workspace`.

- Exits 3 before it changes anything outside OpenCode, or when no
  live agent runs the caller's session or that session has no reply
  to take its model from. A Pi caller gets `hub cannot launch a
  successor from a Pi session yet`.

### watch

`hub watch start [--run DIR]` names this hub as the run's hub and
starts the watch when none runs on this machine. Run it once in the
hub's own pane. Prints `hub watch started; it watches the workers of
NAME`, or `hub watch runs; it watches the workers of NAME`.

- Exits 3 with `hub watch reads only DIR/herdr-hub.* folders` for any
  other run folder, or `hub watch run did not start: REASON`.

The watch is one program per machine, outside every chat. Every 5
seconds it reads each `~/.local/state/herdr-hub.*` run that has a
hub. It prods a worker that `start`, `launch` or `adopt` added to the
run and that sat idle 10 minutes owing a report, once for each report
it owes. A worker owes a report from when it was added, and again from
each message that reaches it. A worker two runs added belongs to the
one that added it last. A worker started by an older `hub`, which
added no workers, is watched only after `hub adopt NAME`. When the
worker sits idle 10 more minutes without the report, the hub's next
`next` prints
`no report from NAME after a prod`. It also prods a worker whose wait
ended. It marks an added blocked worker "needs you". Each minute it
also sets the mark of every worker on this PC, as `hub flag` does.
So the mark of a worker that is not blocked and has no saved wait is
gone within two minutes. Its first such pass on a PC saves a flag wait with the text
`flagged before 1.0, no reason saved` for each session marked by hand
before waits were saved, and clears no mark before that. When a report
waits 10 minutes with no `next` line, the hub's next `next` prints
`missed report NAME`. When the
run's hub is gone, it notifies the phone instead, for reports from
the last day. It never types into a hub's pane. Its lock and log are
in `~/.local/state/pde/hub/`. The `hub-watch` systemd user unit keeps
it running on full installs.

The watch also asks each idle OpenCode session on this machine at
150k context or more to hand off, with or without a hub. It never
asks a hub, or a session in the `desk` workspace. The ask starts
`hub watch: your context is about 152k` and names
`hub launch --successor`. It comes again at each 20k more, such as
170k and 190k.
`hub/handoff-asks.json` keeps the highest context asked for each
session, so a restarted watch does not ask again at the same step.

The watch also reads `~/.local/state/pde/update.json`, which
`pde-installer update` writes. For each new `failed` or `skipped`
result it sends the phone one notification, titled
`pde-installer update failed` or `pde-installer update skipped`, with
the reason. The same result again sends nothing, even after a restart,
since the watch keeps the last result in `hub/update-seen.json`.

While the user is away, the watch also reads the wait list once a
minute, as `hub waiting` lists it. When waits came in since its last
look, it sends the phone one notification, titled `1 new wait` or
`3 new waits`, whose text names the first five as session or card
and text, such as `docs-fix needs the API key`, then `+2 more`.
`hub/wait-notices.json` keeps each sent wait by its ID and asked
time, so each wait is sent once, even after a restart. A wait that
leaves the list and comes back, such as a card that stalls again, is
sent again, since the file drops each wait a whole read no longer
lists. A session flagged again gets a new asked time, so it is sent
again too. A read that could not list every wait sends and drops
nothing that minute. When the file is missing, and at the start of
each away period, the watch saves the waits listed then as sent and
sends nothing, so a wait filed in the minute before `hub away` never
reaches the phone. A file that does not parse stops these
notifications, and the watch logs `wait notice not sent` with the
parse error. To recover, delete
`~/.local/state/pde/hub/wait-notices.json`; the next check saves the
waits listed then and sends nothing.

The watch also does what `hub restore-sidebar` does in each check.
Every 5 minutes it sets the missing `go_to` tags and the desk row on
each saved machine too, for a machine whose Herdr runs without the
`pde.hub` plugin, and clears none there. The user's Herdr lists those
machines' agents through its own filter.

The watch also runs the jobs in `~/.config/pde/hub-jobs.toml`.
chezmoi installs that file from `chezmoi/dot_config/pde/hub-jobs.toml`
with one job, `clean`, which runs `hub clean --open-runs` every 30
minutes. An edit to the installed file is lost at the next
`pde-installer install`, so edit the repository's copy and install
it. The watch reads the file again each minute, so a change needs no
restart. Each `[[job]]` table has these fields, and no others:

- `name`: 1 to 32 lowercase letters, digits and hyphens. No two jobs
  may share a name.
- `every`: how often the job runs, such as `30m` or `2h`. Write a day
  as `24h`, since `1d` does not parse.
- `run`: the program and its arguments, run with no shell. The
  watch's runs look the program up on the `hub-watch` unit's `PATH`,
  `~/.local/bin:/usr/local/bin:/usr/bin:/bin`, so a program in any
  other folder needs its full path.
- `timeout`: how long a run may take, `10m` when left out.

A file that does not parse, an unknown field, a bad value or a name
that comes twice stops every job, not just one. The watch log says
why, and the phone gets `hub job file is broken` once for each broken
version of the file, and once more after the watch restarts. A missing file holds no jobs. Removing a table stops later
runs of its job; a run already going goes on until it ends or
reaches its timeout.

Once a minute the watch starts `hub watch job NAME --by-watch` for
each due job whose run is not still going. A job is due when it never
ran, or when its last run started at least `every` ago, less 30
seconds, so a 30m job runs every 30 minutes and not every 31. The
watch starts at most 2 jobs in one check, and the rest at the next
minute. When it starts, the watch removes the runs that started more
than 90 days ago from `runs.jsonl`.

`hub watch job NAME` runs one job now and prints how it ended, such
as `job clean ok`. It exits 0 however the job ends. When the job
already runs, it prints `job NAME already runs`. The job's command gets the
runner's environment with `HUB_JOB=NAME` added and `HERDR_PANE_ID`
removed. It runs in a process group of its own. A run past its
timeout gets SIGTERM, then SIGKILL 10 seconds later, and ends
`timed_out`. When the runner gets SIGINT, SIGTERM or SIGHUP, as from
Ctrl-C or an install that restarts the watch, it passes the signal on
to the job, sends SIGKILL 10 seconds later, and records the run as
`interrupted`.

The runner's files are in `~/.local/state/pde/hub/jobs/`:

- `runs.jsonl` gets one line per run, with `job`, `by` (`watch` or
  `hand`), `started`, `ended`, `result` (`ok`, `failed`, `timed_out`
  or `interrupted`), `exit` when the command exited, `tail` with the
  last 5 lines of output, and `log`.
- `logs/NAME.log`, the line's `log`, holds the last run's whole
  output.
- `running/NAME.json` marks a run that is going. A runner killed with
  SIGKILL leaves it, and the job's next run records that run as
  `interrupted`.
- `runner.log` gets the output of each runner the watch starts, such
  as a phone notification that failed.

The first run that does not end `ok` sends the phone
`hub job NAME failed`, and the first `ok` run after that sends
`hub job NAME works again`. A job that keeps failing sends nothing
more.

### clean

`hub clean [--run DIR] [--dry-run]` closes the tab of each `to-close`
session and parks each `to-park` session. It acts only on tabs that
hold a session of DIR's run: those `start` or `launch` started from
DIR, those that reported to DIR, and the old hubs DIR handed off from. A
tab with none of them stays open, except in a finished auto run's
workspace, as the next paragraph says. A finished `to-close` session of
another run closes with a tab it shares with DIR's sessions, and the
`closed` line names it. Any other agent there keeps the tab. Another
run's sessions get no `parked` line, and a `kept` line only when the
planned close of a tab they share stops. Only `clean` and `park`
close tabs.

When an auto hub that DIR adopted is `to-close`, every tab in its
workspace, and in the workspace of each session its run's `notes.md`
says it started, may change too. A workspace that holds this hub's
own pane or another hub that stays open is left out, and so is the
user's `desk` workspace. Each agent there is judged by its own
state. A tab of shells that run nothing closes. Herdr closes the
workspace with its last tab. A pane that keeps one of those tabs
open gets a `kept` line. Without `HERDR_PANE_ID`, or when Herdr or
the run folder cannot be read, no workspace closes this way, and only
the old hub's tab closes.

- `closed NAME: WHY` and `parked NAME: KEY in-review`.
- `closed pane PANE-ID: run over` for a tab of shells that run
  nothing, naming each pane, such as
  `closed pane P1, pane P2: run over`, and
  `closed workspace LABEL: run over` once the workspace closed.
- `forgot NAME`: a parked session that is live again.
- `kept NAME: WHY` for each kept session, and for a finished one
  whose tab also holds other work, with `its tab holds other work`.
  In a closing workspace, an agent that is not finished gets one too,
  such as `kept NAME: working`.
- `kept pane PANE-ID: WHY` for a pane that keeps a tab of a closing
  workspace open: `shell in use`, `agent with no name` or `focused`.
- `kept workspaces of OLD: WHY` when clean cannot tell which
  workspaces of OLD's run may close, such as
  `this hub's pane is unknown`.
- `nothing to close` when nothing changed.
- `kept every session: REASON` when `card` or a request file cannot
  be read.
- `--dry-run` prints `would close`, `would park` and `would forget`
  and changes nothing.

`hub clean --open-runs [--dry-run]` cleans each run whose hub this
machine's Herdr lists now, as that hub would from its own pane, and
leaves the runs of hubs that ended. It prints each run folder, then
that run's lines, or `no open hub`. A run folder whose log cannot be
read prints `skipped DIR: why` and is left alone, since its hub is
unknown. When two run folders name the same hub, the one that named
it last is that hub's run, and the other prints
`skipped DIR: hub NAME belongs to a newer run`. An
auto run, a run folder with `approved.md`, prints
`skipped DIR: auto run under way` and is left alone until its auto hub
writes its end brief, `report-auto-hub-N.md`. A run that fails does
not stop the others. The command then exits with the
failure, after the other runs' lines.

### park

`hub park [--run DIR] NAME` parks one `to-park` session: it saves a
record, adds the session to its card and closes its tab. Prints
`parked NAME on KEY`.

- Exits 3 with `no session NAME`, or `NAME stays: REASON`.
- The record keeps the session NAME was launched as, from the
  card's Log, even when a nested `opencode run` made Herdr show
  another. `clean` parks the same way.

### board

`hub board` opens on its first screen, sized for a 40x16 phone
screen. A red `!` row names each fault on top, then five blocks
follow: WAITING ON YOU, SINCE YOU LEFT, ACTIVE, IN REVIEW and QUEUE.
Each block's heading ends in the key of its page, such as `[3]`.
Below 100 columns the blocks stack and show 3, 1, 2, 0 and 0 rows;
from 100 columns WAITING ON YOU and SINCE YOU LEFT sit left of
ACTIVE, IN REVIEW and QUEUE, and show 6, 7, 2, 6 and 0 rows. When
the other blocks are full, a 40x16 screen has no row left for the
QUEUE heading, and moving the choice down scrolls to it. A block
with more rows ends in a dim fold row that sums up the rest, such as
`+ run 24 hub and 2 old questions`, `+ 1 report`,
`+ 3 more, 1 at work` or `+ 2 more`. WAITING ON YOU's fold row names
an auto run's hub by its run, and calls a question not asked today
old. The top line says how long the user was away, then the
board's status, such as `away 1h29m · read 10:42 0.6s`.

- A fault is `hub watcher stopped` while a hub runs and no
  `hub watch` does, `auto run N stalled since ...` for a run
  approved in the last 24 hours that has stalled, as `hub watch`
  tells the phone, or a source the read could not get.
- WAITING ON YOU shows one row per card that waits on the user,
  with its open questions and waiting sessions on that one row. Its
  tag is `answer` when the card has an open question, and `see tab`
  when only a worker waits in its tab. The questions are the ones
  `hub waiting` lists. Rows with a question asked today come first,
  then `see tab` rows, then older questions, newest first. A
  waiting session with no card key has its own row,
  `Hub of auto run 24` for an auto run's hub, else its session name.
  The heading counts the rows. With no hub running, the block shows
  `no hub running`.
- SINCE YOU LEFT shows one row per card that changed after the time
  the board last saved, newest first, such as
  ` 10:40 DEMO-KB-001 Faster search  report`. The row ends in its
  newest event's word: `report` for a worker report, `new worker`
  for a launch and `finished` for a parked worker. Any other event,
  such as a closed session or the hub's own note, shows
  its own text. Events that name an auto run's hub share a row named
  `Hub of auto run 24`, and other events with no card share one
  `hub` row.
  The heading reads `SINCE YOU LEFT AT 19:07  7 cards`, or
  `SINCE YOU LEFT  newest` when no board has saved a time yet. Once
  a time is saved, the block also reads runs whose hub has ended,
  so what a hub did before it ended still shows.
- ACTIVE shows the active cards: those with a worker at work, then
  those with no worker, then the idle ones. Its heading counts them
  against the active limit from `card board`, then the cards at
  work, such as `23, max 16 · 2 working`. The count turns yellow over
  the limit, and `max` is left out when `card board` gave no limits.
- From 100 columns each WAITING ON YOU row has a dim line below it
  with its question or why its tab waits. Each ACTIVE row has one
  with its card's newest event since your visit, such as
  `19:43: new worker`. A row with neither has no such line.
- IN REVIEW counts the cards in review the same way, then the pull
  requests with a failed check, such as `13, max 12 · 1 PR fails`.
  Below 100 columns it shows only its heading.
- QUEUE shows only its heading, with how many cards are todo and how
  many of those are ready to start, such as `118 todo · 12 ready`.
  Page 6's project filter does not change the two counts.
- A row starts with its status word: `you` waits on the user, `run`
  a worker is at work on it, `idle` it has a worker and none is at
  work, `none` it has no worker and `rev` to review. Page 5's pull
  request rows have no status word and end in their check word. A
  worker is at work while Herdr shows it working, or for 30 minutes
  after its `status-NAME.md` in a live hub's run folder last changed.
  A card whose worker waits on the user is not at work, so ACTIVE and
  page 3 list it with the idle cards. The first screen's
  WAITING ON YOU and ACTIVE rows leave the status word out, and
  ACTIVE rows also the project label.
- A row about a card starts with its card key, the ID at the start
  of the card's name, such as `DEMO-KB-001`. An event and a waiting
  session have no card field, so the board takes the card key from
  the first word that holds the key of a card on the board, such as
  `DEMO-KB-001` from the session name `demo-kb-001-build`.
- Keys 1 to 6 open the pages, each under a breadcrumb such as
  `< 3 ACTIVE`: 1 WAITING ON YOU, 2 SINCE YOU LEFT, 3 ACTIVE,
  4 SESSIONS AND MACHINE, 5 IN REVIEW AND PULL REQUESTS and 6 QUEUE.
  Tab steps through pages 1 to 5 and back to the first screen, and
  leaves page 6 out. A tap on the
  breadcrumb, Esc or q goes back, and the first screen chooses again
  the row it had. ? opens the help of the first screen or of the open
  page. r reads again, and q quits from the first screen. Ctrl-C
  quits from anywhere. The board also reads again every 10 seconds.
- The first screen picks rows as pages 1, 3, 5 and 6 do: j, k, the
  up and down arrows, the page keys or the wheel move the choice,
  drawn reversed across the row, and Enter, space or a tap acts on
  it. From 100 columns, h, l or the left and right arrows move the
  choice to the nearest row in the other column. It starts on the
  first row, and a column scrolls to keep the choice in view when
  its rows do not fit, such as below fault rows. A WAITING ON YOU,
  ACTIVE or IN REVIEW row, or its dim line, opens its details. A
  block's heading opens its page, a fault row page 4 and a SINCE YOU
  LEFT row page 2. A fold row opens its block's page with every row
  the fold row sums up shown, so on page 3 IDLE opens. Those rows stay
  shown when the page opens again, as after `+ N more` on a page.
  Blank lines and a dim row such as `nothing new` cannot be chosen.
  From 100 columns the choice runs down the left column, then the
  right. A new read or visit time keeps the chosen row when it is
  still there.
- Below 100 columns the first screen's bottom line reads
  `4 sessions and machine` with `? help` at its right end. From 100
  columns it lists each page's key, help and quit:
  `1 waiting  2 since  3 active  4 sessions and machine  5 review  6 queue  ? help  q quit`.
  On pages 1 to 6 the bottom line reads `esc back  ? help` and the
  status. On a details page and a help page it reads
  `tap or q to go back`, and on a todo card's details page
  `s start  tap or q to go back`.
- `NO_COLOR` turns colors off. Each color means one thing: cyan at
  work, magenta waits on you, green ready for review, passing,
  finished or ok, yellow held up, such as Blocked, `none` or a
  question's age, and red a problem. So the `answer` and `see tab`
  tags are magenta, `fails` is red and `pass` green, and the event
  words `new worker` and `finished` are cyan and green. `idle`, fold
  marks, event times and the Idle and Draft counts are dim. Group
  names are bold in the default color, and their counts take the
  color. Page 4's session rows keep the default color.
- Pages 1, 3, 5 and 6 list cards by group. An open group shows four
  rows, six in WAITING ON YOU and IN REVIEW, then `+ N more`. Page 1
  has no group heading. A tap on a heading folds or opens it, and a
  tap on a row opens its details. j, k, the arrow and page keys or
  the wheel move the choice, and Enter or space acts on it.
- Page 1 lists the WAITING ON YOU rows, each with a line below.
  For a question that line gives the oldest question's age, how many
  more there are and the newest question, such as
  `16 days old, +3 questions: Who updates the docs?`; for a tab it
  says why the worker waits. With a card in review, the page ends in
  `then: review N cards`, which opens page 5. The rows come from
  every hub on this machine that Herdr lists: each
  `~/.local/state/herdr-hub.*` folder whose hub `hub watch start`
  named, auto runs included. The board ignores `HUB_RUN`.
- Page 2 lists the SINCE YOU LEFT cards, such as
  `> DEMO-KB-001 Faster search  report`. A tap on a row shows its
  events, one line each with its time and word, such as
  `   10:40 report`, and the row then ends in its event count. Another
  tap hides them. j, k, the page keys or the wheel scroll the page.
- Page 3 lists WORKING, NO WORKER, IDLE and BLOCKED, and its
  breadcrumb carries the ACTIVE counts. BLOCKED starts folded and
  shows only when it holds a card. IDLE is folded below 100 columns
  and open from 100, and a tap folds or opens it until the width
  crosses 100 again. The todo and draft cards are on page 6, so
  page 3 has no `group:todo`, `more:todo`, `group:draft` or
  `more:draft`.
- Page 4 shows the faults as red `!` rows, or a green
  `hub watcher ok` row when there is none. Then come the file-watch
  slots in use (`WATCH`, with `high` from 90%), free disk (`DISK`)
  and the sessions, grouped as `hub clean` decides: NEEDS YOU,
  AT WORK OR WAITING ON THE HUB, then one fold row for the rest,
  such as
  `> KEPT 11 · SAFE TO CLOSE 3 · PARKED 18`. When it fits, the
  AT WORK OR WAITING ON THE HUB heading also counts the sessions at
  work, such as `AT WORK OR WAITING ON THE HUB 2 · 1 working`; at
  40 columns it has no room. A tap on the fold row
  shows or hides those three groups. Each session row shows the
  name, a context bar full at 150K tokens, the context in thousands
  and why the session is in its group, such as `unpushed review`. A
  why too long for the row goes on the line below it. j, k, the
  arrow and page keys move the choice. A tap on a row only chooses
  it; the bar at the bottom then reads `-> jump to NAME`, and a tap
  on it shows that session in Herdr. Enter also jumps, but only
  after 0.7 seconds with no input, so a stray Enter after a tap does
  not jump. A failed jump shows `jump failed: REASON` on the bottom
  line.
- Page 5 lists IN REVIEW, each card with its pull request's line
  below it, such as `Demo #301 fails`, then OTHER PULL REQUESTS,
  failing first, such as `Demo #60 DEMO-KB-002 Faster board` tagged
  `fails`, `running` or `pass`. A pull request's label is the
  project of a card the read got whose `prs:` link names the same
  repository, else the repository name after `/`, such as `app`.
  Passing pull requests of no card share one row, such as
  `+ 2 pass, no card: #48 #52`. The pull requests come only from the
  `prs` tool's cache, `~/.cache/prs/list.json`. One belongs to a card
  only when the card's `prs:` link names the same repository and
  number. The read gets the note of every active and in-review
  card, so each in-review card whose link names an open pull
  request shows its line. A card whose note cannot be read shows no
  pull request line, and its pull request is listed under OTHER
  PULL REQUESTS. The IN REVIEW heading adds its limit,
  such as `, max 12`, and the OTHER PULL REQUESTS heading its failing
  count, such as ` · 1 failing`.
- Page 6 lists the todo and draft cards in three groups. READY holds
  the todo cards that can start. WAITING ON DEP holds the todo cards
  held back by a card in `depends_on`, each with a line below such
  as `waits on DEMO-KB-001`. DRAFT holds the todo cards with no
  acceptance criteria, then the draft cards, and starts folded. A
  row starts with `you` when its card's next step is the user's.
  f shows one project at a time, each project with a todo or draft
  card in turn, then all again. A card with no project shows only
  under `all`. o switches the sort between `in-progress first`, the
  order `card list` gives, and `needs-you first`, which puts the
  `you` rows on top of each group. The top line names both, such as
  `< 6 QUEUE  all  in-progress first` or
  `< 6 QUEUE  [DevEnv]  needs-you first`, and cuts a long project
  name with `~`. f and o do nothing on the other pages and on the
  first screen, and a new board starts on `all` and
  `in-progress first`. The element ids are `group:ready`,
  `group:waiting-on-dep` and `group:draft` on the headings,
  `more:ready`, `more:waiting-on-dep` and `more:draft` on the
  `+ N more` rows, and `card:KEY` on a card's row, such as
  `card:DEMO-KB-007`. The filter and the sort have no element. Read
  them from `lines[0]`, the top line in the JSON that `--dump` and
  `--send` print.
- A card's details page lists its open questions under the title,
  and each worker's status line with its age, such as
  `api-build 12m ago: tests pass`. It prints the step that `--json`
  gives as `next`, such as `next: review_pr (PR #498)`, or
  `next: pick_up` when the step has no detail. A waiting session's
  page adds its own status line. A question's page shows
  `KEY Q3, asked DATE` and how many days ago it was asked. A details
  page scrolls with j, k, the page keys or the wheel, and any tap,
  Enter, space, q or Esc goes back.
- c, from the first screen or any page, lists the SAFE TO CLOSE
  sessions, each marked `close` or `park`, and ends in `+ N more`
  when they do not fit. The list does not change while it is
  open. y, once the list has been open 1 second and no key came
  for 0.7 seconds, closes and parks the listed sessions,
  from any hub, and shows its output, with a `kept` line for any
  it now keeps. Any other key or a tap cancels. With nothing
  to close or no hub running, c says so and changes nothing.
- s, on a todo card's details page, reads the model a worker of the
  card would run on, and the page shows `reading the model` above
  its bottom line meanwhile. The board then asks
  `Start KEY in PROJECT on MODEL?`. Enter starts the worker in the
  folder of the one running hub that is not an auto run, as
  `hub start --run DIR KEY --model MODEL` does, and shows its
  output. Enter counts once the question has shown for 1 second
  and no key came for 0.7 seconds. Any other key or a tap cancels.
  With none or several such hubs, s says so and starts nothing.
  When the card cannot start, the page shows the reason above its
  bottom line. Under `--control`, s starts nothing and says so.
- A visit is one stretch of the user using the board, ended by
  10 quiet minutes with no key or tap. The board saves the time
  of the user's latest key or tap in
  `~/.local/state/pde/hub/board-seen`, so the next board's
  SINCE YOU LEFT lists what came after that time. Taps while the
  user reads do not start a new visit. The live board writes the
  file at most once a minute, and once more as it quits. `--print`,
  `--dump`, `--control` and `--json` read that time but never write
  it, so an agent's look at the board does not hide news from the
  user.
- The live board saves each read in
  `~/.local/state/pde/hub/board-snapshot.json`. A new board draws
  the saved read at once, with `saved HH:MM · reading` on top,
  until its own first read lands. `--print`, `--dump` and
  `--control` neither save nor load it.
- `--print` prints one screen as text, and `--dump` prints its
  elements as one JSON line. Both draw a new board, starting on
  the first screen, at `--size`, default 40x16.
- `--json` prints one read as one JSON line, for the Pi hub's
  board strip, answer screen, `/board`, `/qr`, `/ql` and `/qt`.
  It holds `read_at`,
  `waits`, the wait list `hub waiting` prints, each wait with its
  `id`, `kind`, `number`, `text`, `card`, `session`, `asked_at` and
  `answer_with`, which is a command or key, or for a card the step's
  detail, `waiting_count`, the list's length and the strip's first
  number,
  `waiting_sessions` with the `name` and `why` of each session that
  waits in its tab, each waiting question split into `text`,
  `choices`, `recommended`, `recommended_why` and `if_no_reply`,
  `session_questions`, each question saved with `hub ask --session`,
  oldest first, with its `id`, `session` and `title` and the same
  split parts,
  the ACTIVE and IN REVIEW counts with their limits, the five
  newest SINCE YOU LEFT rows over all events, `problems`, and
  `away_since`, the time the user went away as `away.json` saves it,
  such as `2026-12-14T17:51:00+00:00`, or null. Its
  counts are the ones the headings show. A failed `card` read of
  questions or cards still exits 0, with a `questions:` or
  `cards:` line in `problems`. When `card board` fails, both
  limits are null. It draws nothing, so it takes no `--size`.
- `--json` also lists the cards. `cards` holds each active and
  in-review card, then the first 20 todo cards, ready ones first,
  each with `key`, `project`, `title`, `stage`, `readiness`,
  `waiting_on`, `next`, `next_detail`, `needs_owner` and
  `work_summary`. `stage` is `card`'s word, such as `in-review`
  with a hyphen. `readiness` is one of `ready`, `waiting_on`,
  `needs_criteria`, `in_progress`, `in_review` and
  `blocked_external`. `waiting_on` is the key or text of
  `depends_on` that the card waits on, and null unless `readiness`
  is `waiting_on`. `work_summary` is a worker's status line, else
  a todo card's first criterion, else null.
- `next` is the card's next step, worked out on each read, as one
  of `approve_request`, `answer_question`, `check_stalled`,
  `resolve_conflict`, `reapprove_card`, `review_refinement`,
  `review_pr`, `fix_ci`, `rebase_pr`, `wait_worker`,
  `start_worker`, `pick_up`, `wait_card`, `add_criteria` and
  `wait_external`. No read gives `resolve_conflict`,
  `reapprove_card`, `review_refinement` or `rebase_pr` yet. A
  reader that meets a word it does not know shows it as text.
  `needs_owner` is true when the step is the user's. `next_detail`
  says what the step is about, such as `PR #336 fails` or
  `waits on DEMO-1`, or is null. For `review_pr` with no open
  pull request it is the hub's own `next:` note, which is free
  text.
- `todo` holds `count`, `ready`, `queued`, which is 0 until a
  pickup queue exists, and `items`, the keys of the listed todo
  cards. `count` and `ready` cover every todo card, while `items`
  holds at most 20 keys. `ready` counts the cards whose
  `readiness` is `ready`. `blocked_count` and `draft_count` count
  the blocked and the draft cards, which `cards` does not list. A
  todo card's facts come from `card list`, so the read adds no
  `card show` for one. It still reads the note of a todo card that
  a session, a parked record or a report names.
- `pending_approvals` lists each pending request with `ref`,
  `id`, `summary`, `session` and `time_left`. `ref` is the short
  name `hub requests` prints, such as `A0016cd`, and `summary` is
  the repository with the action, such as `app #20 merge`.
  `session` is the name of the running session that filed the
  request, or null when no running session did. `time_left` is
  how long until the request expires, such as `3h12m`, or null
  when the hub cannot read when the request last changed.
- `--todo`, with `--json`, lists every todo card in `cards` and
  `todo.items`, not only the first 20. It fails without `--json`,
  and with `--print`, `--dump`, `--control`, `--listen` or
  `--send`. Pi's `/qt` reads it.
- The first screen's element ids are `status`, `fault:N`, and for
  each block `block:SLUG` on its heading, `SLUG:N` on its rows and
  `more:SLUG` on its fold row, where SLUG is `waiting`, `since`,
  `active`, `review` or `queue`. The QUEUE block has only
  `block:queue`, since it has no rows and no fold row. The chosen row
  is `chosen`, and a tap on a row does what Enter on it does. The
  bottom line holds `open:SLUG`, with `machine` for page 4, and
  `help`. A row the fold row sums up comes hidden, with its page's
  key as the step that shows it, such as `press 3`. A row scrolled
  off comes hidden with `press pageup` or `press pagedown`, as on the
  list pages.
- `--listen` shows the live board and also takes steps from
  `board.sock` in `~/.local/state/pde/hub`. From another
  terminal, `hub board --send 'STEP'` does one step on it and
  prints the screen that follows as one JSON line. It exits 2
  when the board cannot follow the step, and 3 when no board
  listens. A step an agent sends and a window resize do not count
  as the user's input, so they do not move the saved time. The
  socket works on Linux and macOS, not Windows.
- A step is `tap ID`, `tap COLUMN ROW`, `press KEY`, `wheel up` or
  `wheel down`. KEY is `enter`, `esc`, `space`, `tab`, `up`,
  `down`, `pageup`, `pagedown`, `ctrl-c` or one character, such as
  `q`. The hidden `--control`, which tests use, takes the same
  steps but never jumps or cleans, reads no model and starts no
  card.

"Screens agents can see and tap" in the [README](../../README.md)
describes the element JSON and the rules every such screen follows.
### auto

The steps of an auto run, in order. Each takes `--run DIR`.

- `hub auto todo` writes the todo cards to `todo.md` and prints
  them, or `No todo cards.`
- `hub auto check` checks `run.md` and prints
  `run N: K cards to run`. Exits 3 with one line per problem.
- `hub auto approve N REPLY` saves `approved.md` when REPLY is
  `approve run N`, and prints `approved run N: K cards`. With
  `--given`, REPLY must name exactly the cards under `## Run`. Exits 3
  when nothing was approved.
- `hub auto now` writes and prints `brief-now.md`: `Auto run N`, one
  line per card and `Questions for you: N`, then
  `- KEY Q3, asked DATE TITLE` for each open question on a card under
  `## Run`. A card with an open
  question gets `(needs you)`. Exits 3 with
  `the run is not approved; start nothing`.

## Commands for the user's screen

- `hub flag [NAME] --why "TEXT"` saves a flag wait for the session
  NAME with the one line TEXT, which says what the session waits
  for, then marks its pane "needs you" and prints `flagged NAME`.
  With no NAME it flags the session it runs in. The wait is kept in
  `~/.local/state/pde/hub/session-waits.json` under the ID
  `flag:NAME`, and `hub waiting` prints it in every hub on this PC.
  A second flag for one session replaces the text, and the log
  `session-waits-log.jsonl` beside the file keeps the old one.
- `hub unflag NAME --why "REASON"` ends the flag wait, logs REASON,
  clears the mark and prints `unflagged NAME`. It ends no session
  question. For a session that is gone it ends the wait and adds
  `NAME is gone, so no mark was cleared`. A mark with no saved wait
  is cleared as well.
- Both exit 3, changing nothing, with `flag needs --why` or
  `unflag needs --why` when `--why` is missing or blank, and with
  `--why must be one line` when it has a line break. Both exit 1
  when `session-waits.json` cannot be read or written, and a file
  that cannot be read is never replaced. When the wait was saved and
  the mark of a hub's row then failed, or the wait was ended and the
  clear of `hub unflag` itself failed, the reason starts
  `hub: saved the wait flag:NAME, but` or
  `hub: ended the wait flag:NAME, but`. With `--machine` no wait is
  saved, so a failed mark is Herdr's own error.
- For a worker on this PC, each then sets the mark of every worker
  on this PC: a blocked session and one with a saved wait are marked,
  and any other mark is cleared. So `hub unflag` leaves the mark of a
  session that is blocked or still asks a question. When that fails,
  the wait stays saved or ended, a last line starts
  `Marks not synced:` and the command exits 0, since `hub watch` sets
  the marks again each minute. A hub's own row is marked and cleared
  only by these two commands.
- Without `--machine`, each then sets the agent list as
  `hub restore-sidebar` does, except `hub unflag` for a session that
  is gone, and adds
  `could not set the go to list: REASON` when that fails. With
  `--machine`, `hub flag` needs a NAME, exiting 3 with
  `hub flag --machine needs a session name` without one. It sets
  the mark, saves no wait and adds
  `no wait saved, since the session is on another machine`, and
  `hub unflag` only clears the mark.
- `hub alive SESSION` prints an OpenCode session's activity, such as
  `42 messages, newest 14:05:09, last tool bash, working`. The last
  word is `working`, `finished` or `stopped`. Exits 1 with
  `no OpenCode session SESSION on this machine`. A Pi session, given
  as the absolute path of its `.jsonl` file, exits 3 with
  `hub cannot read the activity of a Pi session yet`. A SESSION of
  neither shape exits 2 with
  `hub knows no program whose session IDs look like SESSION`.
- `hub go` shows the next hub in the sidebar and prints
  `showing NAME`. `hub go NAME` shows the tab of the session NAME
  instead, as regent's `/q` does on `g`, and exits 3 with
  `no such session: NAME` when Herdr has none. `hub gather` moves
  the hubs' workspaces, and the desk, to the top of the sidebar,
  sets Herdr's agent list as `hub restore-sidebar` does, and prints
  `at the top: IDS` with the workspace IDs. Both exit 3 with
  `no hub is running`.
- `hub desk` makes the `desk` workspace when it is missing, with
  `hub board` in its first tab and a shell in its second, and moves
  it below the kanban hubs. It prints `made desk: board, then shell`
  or `desk is open`.
- `hub desk add NAME` moves NAME's pane into the desk as its last
  tab and prints `NAME is on the desk`. `hub desk rm NAME` moves it
  into a new workspace named NAME and prints `NAME is off the desk`.
  `hub desk move NAME N` makes it the Nth agent on the desk and
  prints `NAME is at place N on the desk`. Each exits 3 with
  `no desk is open; hub desk makes one`, and `rm` and `move` with
  `NAME is not on the desk`. `move` exits 2 with
  `the place must be 1 to COUNT`.
- `hub restore-sidebar [--start-board]` sets the agent list, headed
  `go to`, on this machine: the front hubs, the desk's board and
  agents in tab order, then only the sessions that wait on the user.
  Each run folder without `approved.md` gives one front hub: the live
  agent that last ran `hub next` or `hub watch start` there, when it
  has no name or a hub name other than an auto hub's. They show in
  the order their run folders were made, oldest first. With none, the
  front hub is the live `kanban-hub-N` with the highest N. It moves
  no workspace. With
  `--start-board`, it also runs `hub board` in the desk's first pane
  when that pane's shell runs nothing. It prints
  `changed: NAMES` with each pane whose tag it changed and `desk`, or
  `nothing changed`, then `started the board in the desk` or
  `could not start the board: REASON`. The `pde.hub` Herdr plugin
  runs it with `--start-board` when Herdr starts, and without it each
  time Herdr detects an agent or moves a pane or tab.
