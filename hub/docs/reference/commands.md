# hub commands

`hub COMMAND --help` says what a command does, when to run it and
what its flags mean, with an example. `hub --help` lists the commands,
and [hub flags](flags.md) lists every command's flags. This page
starts with the facts that hold for every command: the exit codes, the
run folder, `--machine` and the environment variables. Then it lists,
as tables, what each command prints and its exit codes. Below a
command's tables it keeps what does not fit a help page, such as the
fields of a config file.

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
file and is otherwise ignored.

| Line | When |
| --- | --- |
| `report NAME written, N lines` | The report is saved. |
| `worktree not recorded: REASON` | Added when git fails. The report is still saved, and its event has no tree hash. |
| `hub watch restarted` | Added when the run has a hub and no watch runs. |
| `hub watch did not restart: REASON` | Added when that restart fails. |

Each saved report adds a `report_recorded` event to `events.jsonl` with the header's fields. With `--raw` the event has no status, summary, checks or review. When the command runs in a linked worktree, the event also holds what git gives, which no header can set:

| Field | Holds |
| --- | --- |
| `files` | Each file that differs from the merge base with the default branch, uncommitted and untracked files included. The default branch is the remote's `HEAD`, else local `main`, else `master`. No fetch runs. |
| `tree_hash` | The tree hash of `HEAD`. It is missing outside a linked worktree and when git failed. `files` is then empty and `dirty` is false, and neither says anything about the worktree. |
| `dirty` | True when uncommitted or untracked files exist. |

A complete example is in `hub/tests/samples/report-with-header.md`,
with the event it produces in
`hub/tests/samples/report-with-header.event.json`:

```json
{"at":"2026-12-14T18:30:00Z","event":"report_recorded","name":"docs-fix","status":"completed","summary":"Fixed the report header check","checks":[{"cmd":"make check","exit":0}],"review":{"verdict":"approved","commit":"1a2b3c4","p0":0,"p1":1},"files":[],"dirty":false}
```

| Exit | Line | When |
| --- | --- | --- |
| 3 | `report header: FIELD: PROBLEM` | A header fails its checks, such as an unknown `status` word. Nothing is written. `--raw` sends the same text as a plain report. |
| 3 | `report header: ---: no closing line` | The first line is `---` and no closing `---` line follows. A report whose first line is `---` is always read as a header. |
| 3 | `report header: yaml: PROBLEM` | The header's YAML cannot be read. |
| 3 | `empty report; nothing written` | The text is empty. |
| 3 | `run this command in your own Herdr pane` | Outside Herdr. |
| 3 | `HERDR_PANE_ID names NAME, which runs another OpenCode session` | No agent runs that session. The line names the pane's program, such as `Pi`, or none for a program `hub` does not read. |
| 2 | `no file FILE; hub report takes no name, so pass FILE or -` | FILE is missing and holds no `/`, as in the old form `hub report NAME`. |

### inbox

| Line | When |
| --- | --- |
| `no held messages for NAME` | The hub holds none. |
| `N held messages for NAME` | It holds some. A `--- HH:MM` line and the text of each message follow. |

### wait

| Line | When |
| --- | --- |
| `hub watch prods NAME once pid PID ends or at HH:MM; end your turn now` | The wait is saved in `waits/NAME.json`. With `--file` the line reads `PATH changes` in place of `pid PID ends`. |
| `hub watch restarted`, `hub watch did not restart: REASON` | Added as [report](#report) adds them. |
| `hub watch: your wait ended, since pid 4242 ended. Check the job and go on.` | The prod NAME gets later. It starts with `hub watch: `. |
| STATE `kept`, WHY `waits on a job` | What `status` shows for NAME while the wait is open. |

| Exit | Line | When |
| --- | --- | --- |
| 2 | An `error:` line | Unless exactly one of `--pid` and `--file` is given. |

## Commands for the hub

### status

Output:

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

| Line or column | What it says |
| --- | --- |
| `hub NAME 131k, ...` | The hub's own line. It adds `: hand off now` after its context at 150k or more. |
| `user here`, `user away since 17:51` | The away state that `hub away` and `hub back` save. On another day the time carries its date, as in `user away since 2026-12-13 17:51`. |
| `watch running`, `hub next running` | `watch` is this machine's `hub watch`, the one `watch start` checks. `hub next` is a `next` waiting for this run folder. Either can read `stopped`, as in `watch stopped, hub next stopped`. A `next` ends after each line, so the hub starts a new one right after. |
| `board active 5 of 16, ...` | The board line. It is `board: REASON` when `card` fails. |
| `blocked 1, oldest 8 days` | Shows only when a card is in that stage, which waits on people outside the team and has no limit. `hub next` never counts these cards. |
| `open 6: ...` | The count of sessions per state. |
| `unread 2: NAMES` | The sessions whose reports are unread. |
| STATE | One of `working`, `hub` (waits on the hub), `flagged` (waits on the user), `kept` (finished, but WHY says what keeps it open), `to-close`, `to-park` and `parked` (no tab, can reopen). |
| STATE `flagged`, WHY `open question` | A session whose todo, active, in-review or blocked card has an open question. A pick with no `Held:` line, which [picks](#picks) describes, does not count, since its work goes on without the user. |
| STATE `hub`, WHY `never reported` | An idle session whose card's work goes on and that never reported, since the hub adopts it. |
| `no session:` | Names active and in-review cards that no session works on. |
| `away: away.json could not be read, so the user counts as here: REASON` | A line at the end of the output, after a blank line, when `~/.local/state/pde/away.json` cannot be read. The hub's line then says `user here`. |
| `away: no OpenCode session got the away line for 17:51; check the pde-away plugin` | A line in the same place, from ten minutes after the user went away. The pde-away plugin for OpenCode tells each session that the user is away, which is the away line, and saves the start time of that away period in `~/.local/state/pde/away-shown.json`. The line shows when that file names another start time or cannot be read. With no such file, as when the plugin is not installed, the line never shows. |
| `--json` | The same facts as one JSON object, except the away state, which `hub board --json` gives as `away_since`. |

### next

It prints one line, or two with a warning, and exits 0. Each report version, blocked state, timed message and board crossing prints once.

| Line | When |
| --- | --- |
| `report NAME (hub 131k)` | NAME wrote a report. |
| `missed report NAME (hub 131k)` | The report waited 10 minutes with no `next` line. |
| `blocked NAME (hub 131k)` | NAME waits for the user. |
| `pr check failed DEMO-12 PR #498 (hub 131k)` | The checks of a pull request that card DEMO-12 links turned to fails. |
| `request finished A0016cd declined: merge #20, demo/app (hub 131k)` | An approval request that a session of this run filed is no longer open. |
| `capacity available: 2 of 3 active, 4 ready (hub 131k)` | A worker slot came free, or a todo card became ready while one was free. |
| `rebase needed DEMO-12: behind by 3 (hub 131k)` | The branch of the card DEMO-12 lacks 3 commits of the repository's default branch. A branch stacked on another card's branch is also compared with the default branch, not with its parent branch. A branch whose text conflicts with the default branch prints `rebase needed DEMO-12: conflict (2 files) (hub 131k)`, where 2 counts the files in conflict. The line comes only while the card's worker runs on this PC, since the check reads that worker's worktree. The hub of the card's worker gets one line each time the default branch's newest commit changes, so no hub is woken twice for one commit. The check reads local refs and never runs `git fetch`, so a board read moves no ref and changes no worktree. It sees a remote commit only after a fetch in any worktree of the repository. A conflict that no rebase can settle, such as a binary file, prints no line. The card's next step is then `resolve_conflict`, and it shows in `hub waiting`. What a hub does with the line is in the herdr-hub skill's `hub-next-lines.md`. While no open run has the card's worker, as while its hub's pane restarts, the line waits for one. With `--json`, `news` is `rebase_needed`, `name` the card and `detail` the words after the colon. |
| `no report from NAME after a prod (hub 131k)` | The watch prodded NAME once for a report it owes, and NAME sat idle 10 more minutes without it. `next` skips the line once NAME has reported since. |
| `not sent NAME: REASON (hub 131k)` | A held message did not arrive. |
| `unsure NAME: REASON (hub 131k)` | A held message may have arrived. |
| `timed message to N sessions: PATH (hub 131k)` | A message stored with `at` reached its time and is held for each session. PATH is the `--file` given to `at`. |
| `board over its limit: active 18 of 16, in-review 18 of 12 (hub 131k)` | Active or in-review holds more cards than its limit. |
| `hand off now: hub at 152k` | The hub should hand off now. |
| `to-close NAMES: WHY; run hub clean` | Sessions that finished, listed once. The same line names `to-park` sessions. |
| `card open after merge KEY: WHY (hub 131k)` | `card merged` left card KEY in its stage, and WHY is its reason, such as `3 unticked in Acceptance Criteria`. Each card prints once for each WHY. A new run prints it again until the card closes or gets a `next:` note. |
| `no hub handoff for OLD -> hub adopt OLD (hub 131k)` | An older hub of the run is open, and no `handoff` named it. Each hub sees this once for each such OLD. |
| `review started NAME (hub 131k)` | With `--start-reviews`, the session review of an old hub whose tab closed has started. |
| `review not started for OLD: REASON; start it from FILE with herdr-handoff (hub 131k)` | Only with `--start-reviews`, when that review could not start. |
| `replaced by a newer hub next` | Another `next` took over. |
| `timeout (hub 131k)` | Nothing came before `--timeout`. |
| `(hub -)` | In place of `(hub 131k)` when the hub's context is unknown. |
| `hub pane has no name -> herdr agent rename PANE NAME` | A second line after every news line, when Herdr gives the hub's pane no name, as it can after the hub's OpenCode restarts. `hub status` prints the same line with its problems. The context is still read by pane ID. `hub handoff`, `hub adopt` and `hub watch start` stop with that line until the pane has a name again. |
| `--json` | One object with the same facts, the second line as `hub_warning`. |

```json
{"news":"report","name":"docs-fix","detail":null,"hub_context_tokens":131204,"hub_warning":null}
```

### send

| Line | When |
| --- | --- |
| `sent NAME` | Delivered. |
| `held NAME: WHY` | Held. WHY is `it is blocked`, `the user is in its pane`, `1 older message waits`, `KIND takes messages when idle` or `its state is unknown`. |
| `reopening NAME; held until it starts` | NAME was parked. |
| `sent OTHER (NAME handed off to it)` | NAME handed off on its card. |

| Exit | Line | When |
| --- | --- | --- |
| 1 | `not sent NAME: REASON` | The message did not arrive. |
| 1 | `unsure NAME: REASON; see sends/FILE` | The message may have arrived. |

### at

| Line | When |
| --- | --- |
| `at 20:00 to NAMES: FILE` | Stored for the named sessions. FILE is the stored file, in `timed/`. |
| `at 20:00 to every live worker: FILE` | Stored with `--all`. |

| Exit | Line | When |
| --- | --- | --- |
| 2 | `20:00 has passed today; give a later time` | The time is not after now. |

### read

| Line | When |
| --- | --- |
| The report's text | NAME has an unread report. The file is then renamed to `report-NAME.HHMM.read`. |
| `unread: NAMES`, `unread: -` | The last line, which names the other unread reports. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `no unread report from NAME` | NAME has no unread report. |
| 2 | `NAME holds no card key; pass --card KEY` | `--card` gives no KEY and NAME holds none. |

### note

| Line | When |
| --- | --- |
| `noted HHMM` | The line `- HHMM TEXT` is added to `notes.md`, after a date heading on the day's first line. |

### rules

| Line | When |
| --- | --- |
| `2. keep app logs for a day` | A live rule: its number, a dot and its text. A rule is a line of `rules.md` that starts with `- `. |
| Any other line of `rules.md`, such as a heading | Printed as it is. A rule that ended is left out. |
| `N live rules, M ended` | After the lines of `rules.md` and the unapproved rules. |
| `unchecked, REASON: RULE` | After the count, for a rule whose end cannot be checked, such as when `gh` fails, the pull request closed without a merge, or the tag is unknown. The rule stays live. |
| `moved N ended rules to rules-archive.md; M live rules left` | `hub rules prune` moved the ended rules. |

| Exit | Line | When |
| --- | --- | --- |
| 1 | A `hub: ` line that gives the reason | `prune` finds a link at `rules-archive.md` or `rules.md.lock`. It moves no rule. |
| 2 | A `hub: ` line that gives the reason | `prune` finds `rules-approved.json` damaged. It moves no rule. |
| 2 | A line that shows the right form | RULE starts with `- ` or with a space, or is empty. `hub` writes the `- ` itself. |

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

With no RUN, `hub rules import` also asks about a rule that ended and
is not pruned yet. The card shows each line it asks about with two
spaces before it, and the yes changes no line of `rules.md`. The yes
also removes `rules-adopt-pending`, since the hashes now keep those
rules live. The exits, the rerun and `--retry` are the ones above.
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

| Part of the card | What it shows |
| --- | --- |
| Label | `Hub` |
| Action | The action in words, such as `add rules`. |
| Place | `FOLDER/rules.md`, where FOLDER is the run folder's name. |
| Full text | It starts with `rules.md in DIR`, the run folder's whole path. Then it shows the change as a diff with each line whole: `-` before a removed line, `+` before an added line and two spaces before an adopted line. |
| Preview in the popup | The same diff in rows of at most 37 characters. A row that goes on with the line of the row above starts with `.. `. The preview holds three rows. When the diff needs more, the third row reads `(N more rows; v shows all)`. |
| Subject | One line of at most 37 characters is the card's subject and is asked on the phone. Any other change has a count as its subject, such as `2 new lines`, and is answered in the Herdr popup or a terminal. |

| Reply of `run` | When |
| --- | --- |
| `approved; added N lines to rules.md`, `approved; replaced N lines in rules.md`, `approved; moved N lines to rules-archive.md` or `approved; recorded the approval of N lines of rules.md` | `run` repeated every check of `prepare` and then wrote only the payload. The line names the action. After its write it records the hash of each `add` and `adopt` line in `rules-approved.json` and takes the hash of each `remove` line out. |
| A nonzero `exit` and `unchanged`, with the reason `prepare` gives | `prepare` would refuse the action, the form of a line, the folder or one of the five files. Nothing is written. |
| A nonzero `exit` and `unchanged`, with a reason that names both paths | The folder's resolved path is not the one the payload holds. Nothing is written. |
| A nonzero `exit` and `unchanged`, with `rules.md changed after the user was asked; ask again` | `rules.md` lacks a `remove` or `adopt` line, holds one more than once, or already holds an `add` line. Nothing is written. |
| A nonzero `exit` and `unchanged` | The payload is not one that `prepare` returned, such as a list, or `rules-approved.json` is damaged. Nothing is written. |

| Exit | Line | When |
| --- | --- | --- |
| 0 | One JSON reply on standard output | Either step read its call. `pdev/docs/reference/request-command.md` lists the fields of each call and reply. |
| 2 | No reply | The call on standard input is not the JSON pdev sends, or its `protocol` is not 1. |

`hub approval prepare|run` is the approval adapter of the tool
`hub-rules`, which a registry file names, as
`pdev/docs/reference/adapter-registry.md` says. No person and no
agent types it. Hub picks the adapter by the call's action. The
tables above describe the rules actions, and the action
`start-auto-run` follows at the end of this section.

`hub rules add`, `change`, `end` and `import` file their change under
`hub-rules` with `request`, the program of pdev, the approval gate.
They hand the change over on standard input, so no request file is
left in the run folder. pdev then starts `hub approval prepare` to
check the change and build the card, asks the user, and starts
`hub approval run` once after a yes. `prepare` checks each input the
same, whoever filed it.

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

`run` follows no symbolic link at `rules-archive.md`, at
`rules.md.lock` or at the temporary file it writes `rules.md` through.
A link put at the first two after the checks stops the run.

`hub auto approve` files an auto run under the tool `hub-rules`, with
the action `start-auto-run`. Its request file is one JSON object
with `run_md`, the whole text of `run.md`, and `asked`, the time of
the ask. `request` answers the same bytes with a saved result for 4
hours, so the time makes each new ask a new request.

For that action, `prepare` refuses:

- A folder that is no `herdr-hub.*` folder right in `~/.local/state`.
- A run folder that holds `approved.md`.
- A `run_md` that is not the text of the folder's `run.md`.
- A `run.md` with no `# Auto run N` title, no `Run tier:` line that
  names T1, T2 or T3, or no card under `## Run`.

It does not read the board, since `card list` can take longer than
the 15 seconds pdev gives `prepare`. `hub auto approve` checks the
cards' stages before it files the request.

The card has the label `Hub`, the action `start auto run` and the
run's number as its target. It has no place, since the number names
the run. Its subject holds the tier, the count and the key of each
card under `## Run`, such as `T1, 2 cards: DEMO-007, DEMO-011`, and
is asked on the phone. The popup's preview shows one row for each
card, cut to 37 characters with `...` at its end. The preview holds
four rows. When the run has more cards, the fourth row reads
`(N more cards; v shows all)`. The full text is `run.md in DIR`, then
`run.md` whole.

`run` repeats every check of `prepare`. It then writes `approved.md`,
which holds `# Auto run N approved`, an `Approved:` line with the
time, an `Approval request:` line with the request's ID, and the text
of `run.md`. It replies `approved run N: K cards`. When a check
fails, it writes nothing and replies with a nonzero `exit` and
`unchanged`.

### brief

```text
Blocked (no action needed)
- DEMO-KB-003, 8 days
  Retry failed uploads
  platform team's review
```

| Line | When |
| --- | --- |
| `board active 5 of 16, in-review 19 of 12; 2 questions` | The first line. |
| `board: REASON` | The first line when the board cannot be read. |
| `blocked 2, oldest 8 days` | After the board line, when cards are blocked. The brief then ends with the list above, which the user need not act on. |
| `approval A0016cd 1h12m left merge #515, demo/app` | One line per pending request of any tool, oldest first. The text after the time left comes from the `card` object in the request's file, as `hub requests` shows it. A pending request does not show once it expires, four hours after its last change. Nor does a request in state `needs a newer hub` or `unknown version`, which [requests](#requests) explains. |
| `requests: 2 files need a newer hub` | Counts the files in state `needs a newer hub` that changed in the last four hours. Update `hub` to read them. |
| The lines of `reviews.md` | After the request lines. |
| `Question KEY Q3, asked 2026-11-25: TITLE` | Starts one section per open question, where Q3 is the card number. An undated item has `undated` in place of the date. Its lines follow as `hub ask` saved them. |
| `Check first: the user wrote in NAME TIME` | Right under the title, for each session on the card where someone typed a message on or after the day the question was asked. `hub send` messages, watch prods, their older `From the hub` and `Your context is about` forms, and the session's first prompt do not count. NAME is the Herdr name, or the session ID when Herdr does not list it. |
| `Nothing waits on the user.` | No request, review or question waits. |
| A board line that ends `questions unread`, then a `questions: REASON` section | `card` cannot list the questions. The brief then never says that nothing waits. |
| No section | A pick, since its work goes on without the user; `hub picks` shows it. A pick whose item has a `Held:` line too gets a section. A `Pick:` line that names no choice's label leaves the item a question. |
| No line | A session wait, which only `hub waiting` prints. |

### waiting

| Line | When |
| --- | --- |
| `5 wait on you: 1 approval, 2 questions, 2 tabs.` | The first line. It counts the waits by kind, held questions too. Each wait is listed once. |
| `Nothing waits on you.` | The first line with no wait. |
| `**Q3. TITLE (KEY, asked 2026-11-25)**` | Starts a question's block, then its lines as `hub ask` saved them. An undated item has `undated` in place of `asked DATE`. |
| `**Q4. TITLE (docs-fix, asked 2026-12-24)**` | A session question, which names its session in place of KEY. Once its session is gone it reads `(docs-fix, session gone, asked 2026-12-24)`. |
| `!   hub watcher stopped (hub watch start)` | A fault, with the command that fixes it in the brackets. |
| `apv A1c57b6 pde #165 merge (3h12m left) /q` | An approval. |
| `tab docs-fix: review the plan (go docs-fix, 3h)` | A session that waits in its tab. A flag wait shows the reason `hub flag --why` saved and how long ago, as `3h`, `40m` or `2d`. A blocked session with no flag wait shows the newest line of its pane, or `blocked, waits for you in its tab` when that cannot be read. A session whose card has an open question has no line, since the question covers it. |
| A tab line that starts with `! ` | A flag wait saved more than a day ago. |
| A tab line that ends `(session gone)` in place of `(go NAME)` | Herdr lists no session of that name and none is parked under it. When Herdr cannot list the sessions, a session counts as gone only if the last mark pass saved it as gone. A session whose parked record cannot be opened does not count as gone; one whose record does not parse does. A flag wait stays listed after its tab closes, until `hub unflag` ends it. |
| `card DEMO-12: TITLE (DETAIL)` | A card whose next step is the user's, such as a stalled one. |
| `rev DEMO-12 review PR #498` | A pull request to review. |
| `Held: N questions, shown once Q1 to Q9 are answered.` | Past Q9, above `Reply like`. It counts the rest. |
| `- sq:12 (docs-fix) TITLE` | Under the `Held:` line, for a held session question. It has no number to answer by, so the line gives its wait ID for `hub answer --wait`. |
| ``Reply like `Q3A`.`` | After the last wait, with the first question's number. |
| `2 picks went ahead without you.` | After the waits. A pick goes on without the user, so it is not listed; `hub picks` lists it. |
| `Went ahead on A. Waits for you: PARTS.` | A held pick is listed as a question, with its `Pick:` and `Held:` lines printed as this one line. The `Held:` line names the parts of its work that wait for the user. |
| `Waits for you: REASON.` | A question that `hub ask --wait REASON` filed has a `Held:` line and no `Pick:` line. It is listed as a question, with that line printed as this one line. `hub board --json` puts the same line first in the question's `text`. |
| `You are away since 17:51. Say "back" when you are back.` | While the user is away, after the waits and the picks line. |
| `Sessions could not be read: REASON` | After the `You are away` line, when the board cannot be read, as when Herdr cannot list the sessions. The list then holds only the questions and the saved session waits. |
| `Question numbers could not be saved: REASON` | The only line, when `~/.local/state/pde/questions.json`, which keeps the numbers, cannot be locked, read or written. |
| `Questions could not be read: REASON` | The only line, when `card` cannot list the questions. Nothing changes. |
| `Session waits could not be read: REASON` | The only line, when `~/.local/state/pde/hub/session-waits.json` cannot be read. No question numbers are given. The file is one for every hub on this PC, so a wait that one hub saved prints in the next. |
| `Sidebar count not set: REASON` | A last line, when the sidebar row could not be labeled. |
| `{"waiting_count":N,"waits":[...]}` | With `--json`, the same list as one line, with the fields that `hub board --json` gives each wait under `waits`. It gives the question numbers and sets the sidebar count as it does without `--json`. |
| Nothing, or one `Sidebar count not set:` line | With `--set-count N`. It reads no card and gives no question numbers. |

The waits follow the first line in this order: faults, then approvals, then every wait older than a day, the oldest first. The rest follow by kind, which is questions, tabs, cards and reviews, the oldest first within a kind. The question numbers and the `Reply like` line cover questions only, and the sidebar count covers every wait.

| Sidebar row of the front hub | When |
| --- | --- |
| `hub busy, N for you` or `hub free, N for you` | N is the first line's number. |
| `hub busy` or `hub free` | Nothing waits. |
| `hub free, away, 2 for you` | The user is away. |

### ask

| Line | When |
| --- | --- |
| `KEY asks 'TITLE'` | The question is the last item of the card's Open Questions, with the next card number and today's date. With `--wait REASON`, here or away, a `Held: REASON` line, such as `Held: merge`, stands right under the title. It keeps the reason on the card, so `hub away` never lists the question and `hub picks add` refuses it. |
| `KEY asks 'TITLE', and goes on with pick A` | The question is a pick, with `--pick`, or while the user is away without `--wait`. A `Pick: A` line stands right under the title, where A is the choice label the `Recommended:` line starts with, in its exact letter case, followed by `,`, `.`, `:`, `)` or the line's end. The work goes on with A until the user answers. |
| `The user is away, so the work goes` and `on with A until the user answers.` | Two more lines, while the user is away, when the question became a pick without `--pick`. |
| `The user is away, but this waits.` and `Recommended: names no single choice.` | Two more lines, while the user is away, without `--pick` or `--wait`, when the `Recommended:` line names no single choice. The question waits. |
| `The user is away, but this waits, as` and `it asks about a merge.` | Two more lines with `--wait` while the user is away. The second names REASON, such as `a merge` for `merge`. Each line that `hub ask` adds while the user is away fits a 37-column phone card; with `--pick` it adds none. |
| `NAME asks 'TITLE' (wait sq:7)` | With `--session`, where `sq:7` is the wait's ID. The question is kept in `~/.local/state/pde/hub/session-waits.json`. |
| `Marks not synced: REASON` | A last line with `--session`, when the marks could not be set. The command still exits 0. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `the question must start with a ## title line` | FILE has no title line. The card is not changed. |
| 3 | `question 'TITLE': PROBLEMS` | FILE lacks the question, two or more `- ` choices, `Recommended:` or `If no reply:`. The card is not changed. |
| 3 | `KEY is in STAGE; the hub lists questions only on todo, active, in-review or blocked cards` | The card is draft, done or dropped. The card is not changed. |
| 3 | `KEY already asks 'TITLE' as QN` | An open question on the card has the same title. The card is not changed. |
| 3 | `question 'TITLE': has a Pick: or Held: line; remove it and pass --pick to make a pick` | FILE has a `Pick:` or `Held:` line. |
| 3 | `question 'TITLE': the Recommended: line names no single choice, so it cannot be a pick; ask it without --pick` | With `--pick`, unless the `Recommended:` line starts with a choice's label as the pick row above says. |
| 2 | An `error:` line | `--pick` with `--wait`. The card is not changed. |
| 3 | `The user is here: ask a plain question. Picks are for auto runs and for while the user is away.` | With `--pick`, when KEY is a card on no live auto run while the user is here. An `away.json` that cannot be read counts as here, and a run whose `events.jsonl` cannot be read counts as not live. The card is not changed. |
| 1 | A `hub: ` line that gives the reason | With `--pick` while the user is here, when Herdr cannot list the agents, or the runs folder or a run's `approved.md` cannot be read. The card is not changed. |
| 3 | `question lacks choices or a recommendation: PROBLEMS` | With `--session`, FILE lacks a part, named as for a card. FILE is checked as for a card, and no stage is checked. No question is saved. |
| 3 | `no such session: NAME` | With `--session`, Herdr lists no session NAME. No question is saved. |
| 3 | `NAME already asks 'TITLE' as sq:7` | With `--session`, the session has an open question with the same title. No question is saved. |
| 2 | An `error:` line | `--session` with `--pick`. No question is saved. |
| 2 | `hub ask takes KEY FILE, or --session NAME FILE` | `--session` with a KEY too. No question is saved. |
| 1 | A `hub: ` line that gives the reason | With `--session`, Herdr cannot list its sessions, or `session-waits.json` cannot be read or written. A file that cannot be read is never replaced. No question is saved. |

### answer

| Line | When |
| --- | --- |
| `Q2 (DEMO-102) Old logs: delete them? -> A: delete them each night` | The echo of `hub answer Q2 ANSWER`. A bare choice label, such as `A`, shows with its choice's text. |
| `Q2 (docs-fix) Deploy tonight? -> A: Deploy from the branch.` | Q2 is a session question, so the echo names the session in place of a card. Its wait ends as with `--wait`. |
| An echo that ends `(same as the pick)`, `(differs from the pick, A)` or `(the pick was A)` | The item of a Q or P answer is a pick, so the hub sees whether the work must change. The second ending is for another choice, and the third for any other answer, such as `B, but test first`. |
| `KEY Q3 answered 'TITLE': ANSWER` | `hub answer KEY N ANSWER` moved the item to Decisions, as the table below shows. |
| `sq:7 (docs-fix) Deploy tonight? -> A` | `hub answer --wait ID ANSWER` added the answer to the log `session-waits-log.jsonl`, beside `session-waits.json`, and removed the wait. |
| `sq:7 (docs-fix) Deploy tonight? dropped: REASON` | `hub answer --wait ID --drop REASON` logged REASON and ended the question with no answer. |
| `Marks not synced: REASON` | A last line with `--wait`, when the marks could not be set as `hub flag` sets them. The command still exits 0. |

| What `hub answer KEY N ANSWER` writes | Where |
| --- | --- |
| `Q3 asked 2026-11-25: TITLE`, or `Q3: TITLE` for an undated item, then the item's lines, and `Answer: ANSWER` last | The card's Decisions. |
| Nothing; item QN is removed | The card's Open Questions. `card` logs the removal as done by `hub`. |

| Exit | Line | When | Next step |
| --- | --- | --- | --- |
| 3 | A `hub: ` line that gives the reason | No question holds the number Q2, or its card or `session-waits.json` no longer has it open under the title the user saw. Nothing changes. | |
| 3 | A `hub: ` line that gives the reason | No pick holds P2, its card no longer has it open, or the item now waits on the user, as a question or a held pick. Nothing changes. | |
| 3 | `the answer must be one line of text` | ANSWER is empty or has a line break. Nothing changes. | |
| 3 | `KEY has no open question QN` | The card has no such open item. Nothing changes. | |
| The failed step's | An error that says the answer was added | The second read or the removal failed, or QN changed since the hub read the card. The question stays open. | A hand edit can give a hand-typed item a new number, so find its number with `card show KEY`, then run `card edit KEY "Open Questions" Q4 --remove` with its number in place of `Q4`. Never run `hub answer` for it again, since that adds a second answer. |
| 3 | `ID is not a session question; end a flag with hub unflag <name> --why` | With `--wait`, the ID does not start with `sq:`. Nothing changes. | |
| 3 | `no session question ID waits; run hub waiting for the open ones` | With `--wait`, no wait has the ID. Nothing changes. | |
| 3 | `the answer must be one line of text` or `the drop reason must be one line of text` | With `--wait`, it is blank or has a line break. Nothing changes. | |
| 2 | `hub answer --wait ID takes ANSWER, or --drop REASON` | With `--wait`, both or neither is given. | |

### picks

| Line | When |
| --- | --- |
| `2 picks went ahead without you.` | The first line. It counts the picks. A held pick is left out, since `hub waiting` lists it. |
| `**P1. TITLE (KEY, asked 2026-12-14)**` | Starts each pick, then a `Went ahead on A.` line and its question. |
| `Went ahead on B. A hub changed the pick from A.` | In place of `Went ahead on A.`, when a hub changed the pick. |
| ``Reply like `P1B` to change one, or `P1A` to keep it.`` | Ends the list. |
| `No pick went ahead without you.` | The only line with no pick. |
| `Not shown: N picks, shown once P1 to P9 are answered.` | Past P9. It counts the rest. |
| `Picks could not be read: REASON` | The only line, when the cards cannot be read. |
| `Pick numbers could not be saved: REASON` | The only line, when `~/.local/state/pde/picks.json`, which keeps the numbers P1 to P9 as `hub waiting` keeps Q numbers, cannot be locked, read or written. |
| `KEY Q3 'TITLE' goes on with pick A` | `hub picks add KEY Q3` made open question Q3 a pick with the label its `Recommended:` line starts with. |
| `KEY Q3 'TITLE' now goes on with pick B, changed from A` | `hub picks change KEY Q3 B REASON` added `Pick: B` right under the title of pick Q3. |
| `pick-changed: Q3 from A to B by NAME: REASON` | The note `change` adds to the card's Log, where NAME is the caller's Herdr name. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | A `hub: ` line that gives the reason | `add`: the card has no open Q3, the item has a `Pick:` line already, or the `Recommended:` line names no single choice. Nothing changes. |
| 3 | `KEY Q3 waits for the user: REASON. It cannot be a pick.` | `add`: the item has a `Held:` line, as `hub ask --wait` adds. Nothing changes. |
| As [ask](#ask) with `--pick` | As [ask](#ask) with `--pick` | `add`, while the user is here, for a card on no live auto run. |
| 3 | A `hub: ` line that gives the reason | `change` outside a named Herdr pane, or REASON is empty or has a line break. Nothing changes. |
| 3 | A `hub: ` line that gives the reason | `change`: the card has no open Q3, Q3 is no pick, B is the pick already, or B is no choice's exact label. Nothing changes. |
| 3 | `KEY is on no live auto run's list: only an auto hub changes a pick.` | `change`: no run whose hub Herdr lists has KEY under `## Run` in its `approved.md`, whether the user is here or away. Nothing changes. |
| 1 | A `hub: ` line that gives the reason | `change`: Herdr cannot list the agents, or the runs folder or a run's `approved.md` cannot be read. |
| 1 | A `hub: ` line that gives the reason | `change`: the `Pick:` line was added and the Log note failed. |

### away

| Line | When |
| --- | --- |
| `Away since 17:51.` | The away state is saved in `~/.local/state/pde/away.json`, which every hub on this PC reads. |
| `Already away since 17:51.` | The user is away already. The first time is kept. |
| `away.json could not be read and was replaced; its earlier periods are lost.` | Added when `away.json` cannot be read. The file is replaced. |
| `Questions that can go on as picks:` | Starts a list of each open question that `hub picks add` can turn into a pick: a question with no `Held:` line whose `Recommended:` line names one choice. One line follows per question, such as `- DEMO-KB-007 Q3 Deploy tonight? (pick A)`. With no such question there is no list. |
| `For each one that need not wait, run` and `hub picks add KEY Q<n>.` | The two lines that end the list. |
| `Open questions could not be read: REASON` | In place of the list, when the cards cannot be read. The command still exits 0. |
| The word `away` on a sidebar row | The row of the first front hub, the hub the "go to" list shows first, as `hub waiting` labels it. A flagged first front hub then reads `needs you, away`. |
| `Sidebar not set: REASON` | A last line, when the label write fails. The command still exits 0. |

| Exit | Line | When |
| --- | --- | --- |
| 1 | A `hub: ` line that gives the reason | `away.json` cannot be written. |

### back

| Line | When |
| --- | --- |
| What `hub picks` prints | The away period ended, so the user reads what went ahead without them. |
| `The user is here.` | The user is here, or `away.json` cannot be read. Nothing is written. |
| No word `away` on the sidebar row | The row of the first front hub loses it. |
| `Sidebar not set: REASON` | A last line, when that label write fails. |

| Exit | Line | When |
| --- | --- | --- |
| 1 | A `hub: ` line that gives the reason | `away.json` cannot be written. |

### typed

```text
2026-12-16 09:14 ses_0a1b2c3d4e5f keep the old logs
2026-12-16 11:02 ses_9f8e7d6c5b4a Q2A
```

| Line | When |
| --- | --- |
| `2026-12-16 09:14 ses_0a1b2c3d4e5f keep the old logs` | One line per message: local time, session ID and text. A Pi session's ID is the path of its session file. A message's line breaks print as spaces. |
| `The user typed nothing since 2026-12-16 00:00.` | The only line with no message. |

| Exit | Line | When |
| --- | --- | --- |
| 2 | `'TIME' is not a date such as 2026-12-16 or 2026-12-16T09:00` | TIME is neither a local date nor a local date and time. |
| 1 | A `hub: ` line that gives the reason | The OpenCode database or Pi's sessions folder cannot be read. |

### week

```text
Median of 3 active days:
30 messages a day (base 100)
40% of half-hours active (base 50%)
Longest gap 111 min (base 60)
```

| Line | When |
| --- | --- |
| `Median of 3 active days:` | An active day has 20 or more of the messages `hub typed` prints. Each number is the median over last week's active days, Monday to Sunday in local time. |
| `30 messages a day (base 100)` | The messages of an active day. Without a baselines file the lines have no `(base ...)` part. |
| `40% of half-hours active (base 50%)` | The half-hours run from a day's first message to its last, and the share counts those that hold a message. |
| `Longest gap 111 min (base 60)` | The longest time from one message to the next on one active day. |
| `No active day last week.` | The only line with no active day. |
| `Your messages last week` | The title of the phone notice that `--send` sends with `moshi-hook notify`. |

| Exit | Line | When |
| --- | --- | --- |
| 0 | `No active day last week.` | The OpenCode database is missing, which counts as no messages. `--send` sends the line. |
| 1 | An error that names the file and line | The OpenCode database cannot be read, or the baselines file cannot be read or has a wrong line. Nothing is sent. |
| 3 | A `hub: ` line that gives the reason | The phone notice was not sent. |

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

- The `hub-week.timer` user unit runs `hub week --send` on Mondays at 09:00, and at the next start after a missed Monday. A failed run tries again 10 minutes later, and the unit gives up after 3 runs within an hour. A run can fail after the phone got the notice, so the phone can get it up to 3 times.

### transcript

```json
{"program":"pi","session":"/srv/demo/.pi/agent/sessions/--srv-demo--/2026-12-16T09-00-00-000Z_0a1b.jsonl","context_tokens":41200,"title":"demo-hub","entries":[...],"subagents":[]}
```

| Field | What it holds |
| --- | --- |
| `entries` | Each user message, reply and compaction in the order the program saved them. A reply has its provider, model, tokens and tool calls, each call with its input, its output and `is_error`. A failed call's output is its error message. |
| `subagents` | Each OpenCode subagent with its replies' models and tokens. hub reads no Pi subagents. |
| `context_tokens` | The context by the program's own count, as `hub status` shows it. |

| Exit | Line | When |
| --- | --- | --- |
| 2 | `hub knows no program whose session IDs look like ID; pass --program` | The shape of ID cannot tell its program, and `--program` is not given. |
| 3 | A `hub: ` line that gives the reason | No session is named and none is found, or `--card` names a key no card has. |
| 1 | A `hub: ` line that gives the reason | The named session is not on this machine, the program's data cannot be read, or with `--card` the card cannot be read. |

- `--card KEY` prints one such line for each session of the card,
  oldest first, and nothing for a card with no sessions. A session
  its program no longer has is left out and named on standard error.

### timeline

```text
state: in_progress, next: wait_worker
2026-12-14       active: by worker-1
2026-12-14 09:00 merge_wait_told card=DEMO-KB-007 why=checks
2026-12-14 09:30 delivered name=demo-kb-007-impl via=prompt
```

| Line | When |
| --- | --- |
| `state: in_progress, next: wait_worker` | The first line: the card's state now, as one board read gives it. It holds the `readiness` word of `hub board --json`, then the `next:` line of the card's details page. A done or dropped card has none. When the board cannot be read, as without Herdr, the line is left out and standard error says why. |
| `2026-12-14       active: by worker-1` | One line of the card's Log: its day, a blank time, then its text. A Log line has no time, so a day's Log lines come before that day's events. |
| `2026-12-14 09:30 delivered name=demo-kb-007-impl via=prompt` | One event about the card from a run's `events.jsonl`: its local time, its event word, then each other field as `name=value`, with a list of texts joined by commas. A field whose value is an object, null, an empty list or a list that holds anything but texts is left out. An event is about the card when its `card` field is KEY, or when it names a session of the card: one the card's Log links, or one whose name starts with the key in any case. |

| With | It prints |
| --- | --- |
| `--json` | One JSON object per line. The state line is `{"state":CARD}`, where CARD is the card's object in the `cards` list of `hub board --json`. A Log line is `{"day":"2026-12-14","log":"active: by worker-1"}`, and an event is the object of its `events.jsonl` line, with every field. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `no card KEY` | No card has KEY. |
| 1 | A `hub: ` line that gives the reason | The card or a run folder cannot be read. |

- The last 7 days are today and the 7 days before it, by local day.
  A card with nothing in them prints only its state line.

### usage

```json
{"program":"opencode","session":"ses_0a1b","title":"Fix login","at_ms":1797440400000,"provider":"claude-code","model":"claude-opus-5-5","tokens":{"input":3,"output":20,"reasoning":5,"cache_read":900,"cache_write":40}}
```

| Field | What it holds |
| --- | --- |
| `program` | `opencode` or `pi`. |
| `at_ms` | The step's time in milliseconds since 1970. |
| `tokens.input` | The input tokens without cache reads, which `cache_read` counts. |
| `tokens.reasoning` | 0 for Pi, which counts reasoning in `output`. |
| `provider`, `model` | `?` when the program did not save it. |
| `title` | `null` when the program did not save it. |

| Exit | Line | When |
| --- | --- | --- |
| 2 | `'DATE' is not a date such as 2026-12-16` | DATE has another form. |

### requests

```text
REF      SESSION           STATE    AGE    SUMMARY
Aaa0004  demo-008-impl     pending  5m     merge #20, demo/app
Aaa0002  demo-007-impl     expired  5h00m  Tracker: close issue #12, PROJ project
```

| Line or column | When |
| --- | --- |
| One row per request | Newest change first: each live session's requests changed in the last day, and every open request whatever its session. |
| SESSION | `-` when no live session filed the request. |
| AGE | Counts from the last change. |
| SUMMARY | From the `card` object every tool saves in its request file: the tool's label when the card has one, the action and its target, then the place. A card with a label and no action shows `Tracker, PROJ project`. It is `-` for a file with no card or an empty one. `--json` gives it under the `summary` key. |
| `time_left` | `--json` only. How long a pending request has before it expires, such as `3h55m`. `null` for a request in any other state, and when the hub cannot read when the request last changed. |
| `No requests from live sessions in the last day.` | There are no rows. |
| `requests: N files did not parse` | A last line, which names unreadable files. |

| STATE | When |
| --- | --- |
| The file's `state` | No case below holds. |
| `expired` | A pending or approved request four hours after its last change, when it can no longer run. |
| `running`, four hours after its last change | A run that died. It shows only as a live session's request. |
| `needs a newer hub` | The file's version is a whole number larger than the one this hub knows, at any age. A newer pdev wrote it and may still answer or run it. The hub cannot tell whether it waits, so it never counts the file as open. `hub clean` keeps the session that filed it for four hours after the file's last change, with the reason `request needs a newer hub`. Update `hub` to read its state. |
| `unknown version` | The file has no version, or any other version. No pdev answers or runs such a file, and the hub never counts it as open. `hub clean` keeps the session that filed it for only an hour after the file's last change, as it does for a request that ran. |

### handoff

Output:

```text
started NAME on MODEL; its first reply ran at EFFORT
review handoff PATH
```

| Line | When |
| --- | --- |
| `started NAME on MODEL; its first reply ran at EFFORT` | The next hub started. For a regent hub the line reads `started NAME in regent on MODEL; ...`. |
| `review handoff PATH` | The handoff of this hub's session review is written. A review session's title comes from it, as [launch](#launch) says for a worker with no card. |
| `no session review: hub cannot read this hub's session` | In place of the line above, when this hub runs in a program hub cannot read, such as Claude Code. |
| `warning: N live rules, over 40; run hub rules prune and ask the user which to end` | Added when `hub rules` would count more than 40. |
| `could not put the hubs on top: REASON; hub gather tries again` | Added when the hubs could not move to the top of the sidebar. |
| `## The user is away` | A section the handoff file gains while the user is away. It gives the time with its date. |

| Exit | Line | When | Next step |
| --- | --- | --- | --- |
| 3 | A line that names the cause | Before it starts anything, when no live rule names a model for the harness, the handoff file does not exist, or it runs outside the hub's pane. | When only an unapproved rule names the model, the line says to run `hub rules import`. |
| 3 | A line that names the rule | Before it starts anything, when the `--regent-model` line names no thinking level, the `#medium` of `--regent-model 'claude-bridge/claude-sonnet-5-5#medium'`. | |
| 3 | `pi does not list the model MODEL; run hub rules add with a --regent-model rule that names a model pi lists` | Before it starts anything. | |
| 3 | `regent: FILE is missing; run pde-installer install` | Before it starts anything, when the regent copy or the Claude bridge is missing. | |
| 1 | The tool's message | Before it starts anything, when `regent --pi-args` or `pi --list-models` fails for another reason. | |
| 3 | `started NAME, but REASON` | A step after the start failed. | Do not run it again, since the next hub already runs. |

### adopt

| Line | When |
| --- | --- |
| `adopted OLD; hub clean closes its tab once it is idle, then hub next --start-reviews starts review-OLD` | OLD is a hub, and its review handoff is written. |
| `adopted OLD; hub clean closes its tab once it is idle` | OLD is a hub whose session hub cannot read, so no review handoff is written. The next line says so. |
| `no session review: hub cannot read this hub's session` | After the line above. |
| `adopted worker NAME; hub watch watches it now` | NAME is not a hub. |
| `could not put the hubs on top: REASON; hub gather tries again` | Added when the hubs could not move to the top of the sidebar. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `OLD is not an auto hub or an older hub left without hub handoff` | OLD is a hub that `adopt` cannot take over. |
| 3 | `OLD has sent no end brief to this run folder yet` | OLD is an auto hub with no `report-OLD` file, read or unread, in the run folder. |

### start

| Line | When |
| --- | --- |
| `wrote PATH` | The handoff is written. PATH is `~/.local/state/pde/handoffs/YYYYMMDD-<key>-<role>.md`. The lines of [launch](#launch) follow. |
| The handoff's text | With `--dry-run`. |
| `{"handoff":"PATH","model":"MODEL"}` | With `--dry-run --json`, as one line. |

It exits before it moves the card or starts a worker. The first seven rows are checked in this order:

| Exit | Line | When |
| --- | --- | --- |
| 3 | `no card KEY` | `card list` holds no such card. |
| 3 | `KEY not todo (STAGE): only a todo card starts` | The card is in another stage. |
| 3 | `KEY no criteria: add a checkbox under Acceptance Criteria` | The card has no criteria. |
| 3 | `KEY waits on DEP: finish DEP or take it out of depends_on` | DEP, an entry of its `depends_on`, is a card that is not done or was dropped, or names no card. |
| 3 | `KEY paused; handoff PATH: start it from that handoff with hub launch` | The newest `paused; handoff PATH` line in the card's Log, in any letter case, has no later move to `active`. |
| 3 | `KEY project not mapped: add [project.NAME] to FILE` | The projects file has no row for the card's project. |
| 3 | `KEY handoff exists: move PATH away or start with hub launch` | A file at the handoff's path holds other text, such as a handoff written by hand. A start keeps a file that already holds the same text. A dry run does not look for the file. |
| 3 | A line that names the key | The key is too long for a worker's name. |
| 2 | An `error:` line | `--json` without `--dry-run`. |
| 1 | `FILE: REASON` | The projects file does not parse, or the row's `repo` is not an existing folder. |
| 1 | `SCRIPT: REASON` | The routing script fails. |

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

Output:

```text
started NAME (PANE) on MODEL
new workspace LABEL
card list shows no KEY, so no card is linked
```

| Line or text | When |
| --- | --- |
| `started NAME (PANE) on MODEL` | The worker started. With `--harness agy` it reads `started NAME (PANE) in agy on MODEL`. Without `--model`, MODEL is the one the routing script picks for `--kind`, `orchestrator` by default. |
| `new workspace LABEL` | Only when it made a workspace. |
| `card list shows no KEY, so no card is linked` | Only when NAME holds a key that no card has. |
| `the session has no title, since /rename failed: REASON` | Only for an agy worker whose `/rename` failed. The launch goes on. |
| `Handoff PATH` | A note the card gets, with the worker's session. An agy worker's card gets no session, since Herdr reports no session ID for agy. `notes.md` gets a line too. |
| The session's title | NAME and then the card's title, or for work with no card the first `# ` heading of HANDOFF, without a leading `Handoff:`. The words after NAME end at the last whole word within 48 characters, and a HANDOFF with no heading gives NAME alone. OpenCode takes the title as `--title` of PDE's `opencode` launcher, Pi as `--name`, and agy as `/rename`, sent before the handoff prompt. |

| Exit | Line | When | Next step |
| --- | --- | --- | --- |
| 2 | `--model is required for an OpenCode worker` | `--harness opencode` without `--model`. | |
| 2 | `--kind needs --harness agy` | `--kind` for an OpenCode worker. | |
| 1 | The routing script's message after its path | With `--harness agy` and no `--model`, before it changes anything, when the script finds no model, such as when `agy models` lists none of the kind's models. | Launch again once a model is back, or pass `--model`. |
| 3 | A line that names the cause | Before it changes anything, when HANDOFF does not exist, a live agent is named NAME, or work with no card runs outside the hub's pane. With `--harness agy`, also when the current folder's path is not UTF-8. | |
| 1 | `card`'s message | `card` refuses the move to active, such as past the active limit. Nothing changed. | |
| The failed step's | `moved KEY to active, but REASON` | A failure after the move. | |
| The failed step's | `started NAME, sent the handoff prompt, added the card note, but REASON` | A failure after the start. The line lists each later step that finished. | The hub does the rest by hand. Running it again refuses, since NAME already runs. |
| 3 | A line that names the cause | With `--successor`, before it changes anything, outside OpenCode, or when no live agent runs the caller's session or that session has no reply to take its model from. | |
| 3 | `hub cannot launch a successor from a Pi session yet` | With `--successor`, for a Pi caller. | |
| 2 | An `error:` line | `--successor` with `--harness`, `--model` or `--workspace`. | |

### watch

| Line | When |
| --- | --- |
| `hub watch started; it watches the workers of NAME` | `watch start` started the watch. |
| `hub watch runs; it watches the workers of NAME` | `watch start` found a watch that runs on this machine. |
| `job clean ok` | `watch job clean` ran the job. The last word says how it ended. A run past its timeout ends `timed_out`, and one whose runner got a signal is recorded as `interrupted`. |
| `job NAME already runs` | `watch job NAME` found the job running. |
| `a scan already runs` | `watch wake` found another scan running. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `hub watch reads only DIR/herdr-hub.* folders` | `watch start` with any other run folder. |
| 3 | `hub watch run did not start: REASON` | `watch start` could not start the watch. |
| 0 | `job NAME` and how it ended | `watch job`, however the job ends. |
| 0 | nothing, or `a scan already runs` | `watch wake`, also when Herdr or the board read fails. |
| 1 | `hub: REASON` | `watch wake` could not read or write a file of its own, list the runs folder, read the request folder or write a run's log. |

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

Once a minute the watch starts a scan, `hub watch wake`, which reads
the board and hands each wakeup, such as a failed check or a needed
rebase, to the hub that owns it, as [watch](../explanation/watch.md)
explains. With no running hub, a scan reads only the cards that the
names of local sessions and saved waits give, such as `DEMO-12` for
`demo-12-impl`, and hands nothing. Each scan that reads every run's
log also writes the wakeups that no running hub could take, one per
card, whole to `~/.local/state/pde/hub/wake-faults.json`. A scan with
a running hub whose card list could not be read writes no file, so the
last file stands. A scan with no running hub saves nothing in
`hub/wakeups.json`, so a hub that starts later still gets each failed
check and needed rebase.

Once a minute the watch also looks for faults and writes them whole to
`~/.local/state/pde/hub/faults.json`, even when it finds none. The
board and `hub waiting` show the file's faults while the file is under
3 minutes old. An older or missing file while a hub runs shows only
`hub watcher stopped`. The faults are:

- `NAME is not listening, N reports unread`, when a hub's run holds a
  report unread for 10 minutes, no `hub next` waits in that run and the
  hub's pane is idle, done or blocked. A hub at work in a long turn
  gives no fault. Answer it by going to the hub's tab.
- `N tabs belong to no live hub`, the count of tabs that hold a
  session of a run whose hub ended. `hub clean --orphans --dry-run`
  lists them.
- `CARD PR #N fails, no hub to fix it`, and the same with
  `request REF STATE` or `needs a rebase`, when a wakeup of a card
  with a session has no running hub to take it. The watch adds these
  from `wake-faults.json` while it is under 15 minutes old. With no
  hub, a finished request counts only when a scan with a hub saw it
  waiting. Answer it with `hub status`.

The watch also does what `hub restore` does in each check.
Every 5 minutes it sets the missing `go_to` tags and the desk row on
each saved machine too, for a machine whose Herdr runs without the
`pde.hub` plugin, and clears none there. The user's Herdr lists those
machines' agents through its own filter.

The watch also runs the jobs in `~/.config/pde/hub-jobs.toml`.
chezmoi installs that file from `chezmoi/dot_config/pde/hub-jobs.toml`
with two jobs. `prs` runs `prs refresh` every 10 minutes, and `clean`
runs `hub clean --open-runs` every 30 minutes. An edit to the
installed file is lost at the next `pde-installer install`, so edit
the repository's copy and install it. The watch reads the file again
each minute, so a change needs no restart. Each `[[job]]` table has
these fields, and no others:

- `name`: 1 to 32 lowercase letters, digits and hyphens. No two jobs
  may share a name.
- `every`: how often the job runs, such as `30m` or `2h`. Write a day
  as `24h`, since `1d` does not parse.
- `run`: the program and its arguments, run with no shell. The
  watch's runs look the program up on the `hub-watch` unit's `PATH`,
  `~/.local/bin:~/.local/share/aquaproj-aqua/bin:/usr/local/bin:/usr/bin:/bin`,
  so a program in any other folder needs its full path. The `gh` in
  `~/.local/bin` is a wrapper that runs aqua's `gh`.
- `timeout`: how long a run may take, `10m` when left out.
- `idle_for`: optional. The watch starts the job only after no
  session on this PC has worked for this long, such as `1h`. Hub
  sessions do not count, but every other session on this PC does,
  also one that no hub started.
  The count starts again when the watch restarts, and when a check
  fails, as it does while Herdr cannot list its agents.
- `quiet_hours`: optional. The watch does not start the job between
  these two local times, such as `"22:00-07:00"`.
- `when_away`: optional. With `true`, the watch starts the job only
  while the user is away.

A job the watch holds back stays due, and starts in the first minute
each key it names allows. `hub watch job NAME` runs it at once.
This job runs once a day, on an idle PC, in the daytime, while the
user is away:

```toml
[[job]]
name = "tidy"
every = "24h"
run = ["hub", "clean", "--open-runs"]
idle_for = "1h"
quiet_hours = "22:00-07:00"
when_away = true
```

An older `hub` treats the three keys as unknown fields, and an older
`prs` has no `refresh`. To go back to an older version, install it as
usual and change nothing by hand. `pde-installer install` runs
`chezmoi apply --force`, which puts back that version's job file,
with no `prs` job and none of the three keys.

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
more. `prs refresh` tries a failed fetch once more after 5 seconds, so
a brief GitHub or network failure sends nothing. A longer outage
still sends `hub job prs failed`, then `hub job prs works again`.

The watch also clears a network share that hangs, when
`~/.config/pde/hub-share.toml` names a probe and a clear command.
Without that file it does nothing. The file has two fields, each a
program and its arguments, run with no shell:

```toml
probe = ["cat", "/media/share/.hub-probe/probe.txt"]
clear = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "nas", "sudo", "-n", "/usr/local/bin/endsmbsession"]
```

chezmoi does not install this file, since its values differ on each
machine. [Clear a hung share](../how-to/clear-hung-share.md) sets it
up for a Synology NAS. The watch reads the file each minute, so a
change needs no restart.

Each minute the watch starts the probe, unless the last one still
runs. A probe that runs 30 seconds counts as a miss, and so does each
later minute it goes on running. After two misses in a row the watch
runs the clear command and stops it after 30 seconds. Its output goes
to `~/.local/state/pde/hub/share-clear.log`.

The watch clears at most once in 10 minutes. It counts them from the
log's modified time, so the wait holds across a restart of the watch.
One hang gets at most 3 clears; then the watch stops clearing. The
watch keeps that count in memory, so a restart starts it again. A hang
ends, and the count starts again, only when a probe exits 0. A probe
that ends with an error, as a soft mount's read can while the server
is down, ends no hang.

The phone gets one of these notifications:

- `Hung share not cleared`, with the command's last output line, when
  the clear command fails.
- `Hung share not cleared` when the clear command ran and the next
  probe misses too.
- `Share clearing stopped` once, when a fourth clear in the same hang
  would be due.
- `Share answers again` when a probe exits 0 after a clear.

A share file that does not parse, and a probe that ends with an
error, such as for a missing probe file, each add one line to the
watch log. The check runs on a thread of its own, so a `card` call
that waits on the hung share does not hold up the clear. When that
thread ends, the watch log gets `share check stopped`.

### clean

| Line | When |
| --- | --- |
| `closed NAME: WHY` | A `to-close` session's tab closed. A finished `to-close` session of another run that shares the tab is named here too. |
| `parked NAME: KEY in-review` | A `to-park` session is parked. Another run's sessions get no `parked` line. |
| `closed pane PANE-ID: run over` | A tab of shells that run nothing closed. The line names each pane, such as `closed pane P1, pane P2: run over`. |
| `closed workspace LABEL: run over` | The workspace closed. |
| `forgot NAME` | A parked session is live again. |
| `kept NAME: WHY` | For each kept session, and for a finished one whose tab also holds other work, with `its tab holds other work`. In a closing workspace, an agent that is not finished gets one too, such as `kept NAME: working`. Another run's session gets one only when the planned close of a tab it shares stops. |
| `kept pane PANE-ID: WHY` | A pane keeps a tab of a closing workspace open. WHY is `shell in use`, `agent with no name` or `focused`. |
| `kept workspaces of OLD: WHY` | Clean cannot tell which workspaces of OLD's run may close, such as `this hub's pane is unknown`. |
| `nothing to close` | Nothing changed. |
| `kept every session: REASON` | `card` or a request file cannot be read. |
| `would close`, `would park`, `would forget` | With `--dry-run`, which changes nothing. |

With `--open-runs` it prints each run folder, then that run's lines:

| Line | When |
| --- | --- |
| `no open hub` | No run has an open hub. |
| `skipped DIR: why` | The run folder's log cannot be read. It is left alone, since its hub is unknown. |
| `skipped DIR: hub NAME belongs to a newer run` | Another run folder named the same hub later. |
| `skipped DIR: auto run under way` | DIR is an auto run, a run folder with `approved.md`, whose auto hub has not written its end brief, `report-auto-hub-N.md`. |

With `--orphans` it prints each run folder whose hub ended, then that run's lines:

| Line | When |
| --- | --- |
| `no ended run` | No run whose hub ended holds a session to clean. |
| `skipped DIR: why` | The sessions of DIR, a run whose hub ended, cannot be read. The sessions only it names stay, and the other runs are still cleaned. |
| `skipped DIR: auto run under way` | As with `--open-runs`. |

| Exit | When |
| --- | --- |
| The failed run's exit code | With `--open-runs` or `--orphans`, a run failed. The command exits after the other runs' lines. |
| 1 | With `--orphans`, `session-waits.json` cannot be read. No tab closes. |
| 3 | With `--orphans`, a run's log or the sessions of a run with an open hub cannot be read, since that run may name any session. No tab closes, and the error names each such run as `skipped DIR: why`. |

### park

| Line | When |
| --- | --- |
| `parked NAME on KEY` | The session is parked. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `no session NAME` | The run has no such session. |
| 3 | `NAME stays: REASON` | The session is not `to-park`. |

### stop

| Line | When |
| --- | --- |
| `stopped NAME, session saved on KEY` | The worker's session is saved on its card KEY, and its tab closed. |
| `stopped NAME, no card` | The worker has no card, and its tab closed. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `no live session NAME` | The run has no running session NAME. |
| 3 | `NAME stays: it is a hub` | NAME is a hub. |
| 3 | `NAME stays: working, add --force to stop it` | The worker is in its turn, and `--force` is not given. |
| 3 | `NAME stays: its card cannot be read` | `card` cannot read the worker's card. |
| 3 | `NAME stays: its tab holds other work` | Another pane of the tab runs something. |

### board

`hub board` opens on its first screen, sized for a 40x16 phone screen:

| Part | What it shows |
| --- | --- |
| Top line | How long the user was away, then the board's status, such as `away 1h29m · read 10:42 0.6s`. A new board draws the saved read at once, with `saved HH:MM · reading` on top, until its own first read lands. |
| `!` row, in red | One fault each, on top. A fault is `hub watcher stopped` while a hub runs and no `hub watch` does, a fault that `hub watch` saved, such as `kanban-hub-1 is not listening, 2 reports unread`, `40 tabs belong to no live hub` or `DEMO-12 PR #336 fails, no hub to fix it`, `auto run N stalled since ...` for a run approved in the last 24 hours that has stalled, as `hub watch` tells the phone, or a source the read could not get. |
| Block | Five blocks follow: WAITING ON YOU, SINCE YOU LEFT, ACTIVE, IN REVIEW and QUEUE. Each block's heading ends in the key of its page, such as `[3]`. |
| Fold row, dim | A block with more rows ends in one that sums up the rest, such as `+ run 24 hub and 2 old questions`, `+ 1 report`, `+ 3 more, 1 at work` or `+ 2 more`. WAITING ON YOU's fold row names an auto run's hub by its run, and calls a question not asked today old. |
| Dim line below a row | From 100 columns each WAITING ON YOU row has one with its question or why its tab waits. Each ACTIVE row has one with its card's newest event since your visit, such as `19:43: new worker`. A row with neither has no such line. |
| Bottom line | Below 100 columns, `4 sessions and machine` with `? help` at its right end. From 100 columns, each page's key, help and quit: `1 waiting  2 since  3 active  4 sessions and machine  5 review  6 queue  ? help  q quit`. |

Below 100 columns the blocks stack. From 100 columns WAITING ON YOU and SINCE YOU LEFT sit left of ACTIVE, IN REVIEW and QUEUE. When the other blocks are full, a 40x16 screen has no row left for the QUEUE heading, and moving the choice down scrolls to it.

| Block | Rows below 100 columns | Rows from 100 | Heading | Rows |
| --- | --- | --- | --- | --- |
| WAITING ON YOU | 3 | 6 | Counts the rows. | One row per card that waits on the user, with its open questions and waiting sessions on that one row. Its tag is `answer` when the card has an open question, and `see tab` when only a worker waits in its tab. The questions are the ones `hub waiting` lists. Rows with a question asked today come first, then `see tab` rows, then older questions, newest first. A waiting session with no card key has its own row, `Hub of auto run 24` for an auto run's hub, else its session name. With no hub running, the block shows `no hub running`. |
| SINCE YOU LEFT | 1 | 7 | `SINCE YOU LEFT AT 19:07  7 cards`, or `SINCE YOU LEFT  newest` when no board has saved a time yet. | One row per card that changed after the time the board last saved, newest first, such as ` 10:40 DEMO-KB-001 Faster search  report`. The row ends in its newest event's word: `report` for a worker report, `new worker` for a launch and `finished` for a parked worker. Any other event, such as a closed session or the hub's own note, shows its own text. Events that name an auto run's hub share a row named `Hub of auto run 24`, and other events with no card share one `hub` row. Once a time is saved, the block also reads runs whose hub has ended, so what a hub did before it ended still shows. |
| ACTIVE | 2 | 2 | Counts the active cards against the active limit from `card board`, then the cards at work, such as `23, max 16 · 2 working`. The count turns yellow over the limit, and `max` is left out when `card board` gave no limits. | The active cards: those with a worker at work, then those with no worker, then the idle ones. |
| IN REVIEW | 0 | 6 | Counts the cards in review the same way, then the pull requests with a failed check, such as `13, max 12 · 1 PR fails`. | Below 100 columns it shows only its heading. |
| QUEUE | 0 | 0 | How many cards are todo and how many of those are ready to start, such as `118 todo · 12 ready`. Page 6's project filter does not change the two counts. | It shows only its heading. |

A row starts with its status word, then its card key:

| In a row | Meaning |
| --- | --- |
| `you` | The card waits on the user. |
| `run` | A worker is at work on it. A worker is at work while Herdr shows it working, or for 30 minutes after its `status-NAME.md` in a live hub's run folder last changed. |
| `idle` | It has a worker and none is at work. A card whose worker waits on the user is not at work, so ACTIVE and page 3 list it with the idle cards. |
| `none` | It has no worker. |
| `rev` | It is to review. |
| No status word | Page 5's pull request rows, which end in their check word. The first screen's WAITING ON YOU and ACTIVE rows leave the status word out, and ACTIVE rows also the project label. |
| Card key | The ID at the start of the card's name, such as `DEMO-KB-001`. An event and a waiting session have no card field, so the board takes the card key from the first word that holds the key of a card on the board, such as `DEMO-KB-001` from the session name `demo-kb-001-build`. |

`NO_COLOR` turns colors off. Each color means one thing:

| Color | Meaning | Shown in it |
| --- | --- | --- |
| Cyan | At work | The event word `new worker`. |
| Magenta | Waits on you | The `answer` and `see tab` tags. |
| Green | Ready for review, passing, finished or ok | `pass` and the event word `finished`. |
| Yellow | Held up | Blocked, `none` or a question's age. |
| Red | A problem | `fails`. |
| Dim | | `idle`, fold marks, event times and the Idle and Draft counts. |
| Default | | Group names, in bold; their counts take the color. Page 4's session rows. |

Keys 1 to 6 open the pages, each under a breadcrumb such as `< 3 ACTIVE`. Pages 1, 3, 5 and 6 list cards by group. An open group shows four rows, six in WAITING ON YOU and IN REVIEW, then `+ N more`. Page 1 has no group heading.

| Key | Page | What it shows |
| --- | --- | --- |
| 1 | WAITING ON YOU | The WAITING ON YOU rows, each with a line below. For a question that line gives the oldest question's age, how many more there are and the newest question, such as `16 days old, +3 questions: Who updates the docs?`; for a tab it says why the worker waits. With a card in review, the page ends in `then: review N cards`, which opens page 5. |
| 2 | SINCE YOU LEFT | The SINCE YOU LEFT cards, such as `> DEMO-KB-001 Faster search  report`. A tap on a row shows its events, one line each with its time and word, such as `   10:40 report`, and the row then ends in its event count. Another tap hides them. |
| 3 | ACTIVE | WORKING, NO WORKER, IDLE and BLOCKED, and its breadcrumb carries the ACTIVE counts. BLOCKED starts folded and shows only when it holds a card. IDLE is folded below 100 columns and open from 100, and a tap folds or opens it until the width crosses 100 again. The todo and draft cards are on page 6, so page 3 has no `group:todo`, `more:todo`, `group:draft` or `more:draft`. |
| 4 | SESSIONS AND MACHINE | The faults as red `!` rows, or a green `hub watcher ok` row when there is none. Then come the file-watch slots in use (`WATCH`, with `high` from 90%), free disk (`DISK`) and the sessions, grouped as `hub clean` decides: NEEDS YOU, AT WORK OR WAITING ON THE HUB, then one fold row for the rest, such as `> KEPT 11 · SAFE TO CLOSE 3 · PARKED 18`. When it fits, the AT WORK OR WAITING ON THE HUB heading also counts the sessions at work, such as `AT WORK OR WAITING ON THE HUB 2 · 1 working`; at 40 columns it has no room. A tap on the fold row shows or hides those three groups. Each session row shows the name, a context bar full at 150K tokens, the context in thousands and why the session is in its group, such as `unpushed review`. A why too long for the row goes on the line below it. |
| 5 | IN REVIEW AND PULL REQUESTS | IN REVIEW, each card with its pull request's line below it, such as `Demo #301 fails`, then OTHER PULL REQUESTS, failing first, such as `Demo #60 DEMO-KB-002 Faster board` tagged `fails`, `running` or `pass`. A card whose branch is behind the default branch, or conflicts with it, adds `behind` or `conflict (2 files)` to its pull request's line, such as `Demo #301 pass, behind`. Under OTHER PULL REQUESTS the words show on a line below the card's pull request. Only an active or in-review card with a running worker on this PC is checked. A pull request's label is the project of a card the read got whose `prs:` link names the same repository, else the repository name after `/`, such as `app`. Passing pull requests of no card share one row, such as `+ 2 pass, no card: #48 #52`. The IN REVIEW heading adds its limit, such as `, max 12`, and the OTHER PULL REQUESTS heading its failing count, such as ` · 1 failing`. |
| 6 | QUEUE | The todo and draft cards in three groups. READY holds the todo cards that can start. WAITING ON DEP holds the todo cards held back by a card in `depends_on`, each with a line below such as `waits on DEMO-KB-001`. DRAFT holds the todo cards with no acceptance criteria, then the draft cards, and starts folded. A row starts with `you` when its card's next step is the user's. The top line names the filter and the sort, such as `< 6 QUEUE  all  in-progress first` or `< 6 QUEUE  [DevEnv]  needs-you first`, and cuts a long project name with `~`. A card with no project shows only under `all`. |
| A row's Enter, space or tap | A card's details | Its open questions under the title, and each worker's status line with its age, such as `api-build 12m ago: tests pass`. It prints the step that `--json` gives as `next`, such as `next: review_pr (PR #498)`, or `next: pick_up` when the step has no detail. A waiting session's page adds its own status line. A question's page shows `KEY Q3, asked DATE` and how many days ago it was asked. A card's page ends with a `TIMELINE` block of the Log and event lines `hub timeline KEY` prints, `nothing in the last 7 days` when it has none, or `could not read the timeline: REASON`, and `could not read the card: REASON` when `card show` fails. The board reads the card's note and timeline each time the page opens, never on its 10-second read, and the page shows `reading the timeline` meanwhile, or `reading the card` when it has no note yet. |

Page 5's pull requests come only from the `prs` tool's cache, `~/.cache/prs/list.json`. One belongs to a card only when the card's `prs:` link names the same repository and number. The read gets the note of every active and in-review card, so each in-review card whose link names an open pull request shows its line. A card whose note cannot be read shows no pull request line, and its pull request is listed under OTHER PULL REQUESTS.

| Key | Where | What it does |
| --- | --- | --- |
| 1 to 6 | | Opens that page. |
| Tab | | Steps through pages 1 to 5 and back to the first screen, and leaves page 6 out. |
| Esc, q or a tap on the breadcrumb | A page | Goes back, and the first screen chooses again the row it had. |
| q | The first screen | Quits. |
| Ctrl-C | Anywhere | Quits. |
| ? | The first screen or a page | Opens the help of the first screen or of the open page. |
| r | | Reads again. The board also reads again every 10 seconds. |
| j, k, the up and down arrows, the page keys or the wheel | The first screen and pages 1, 3, 5 and 6 | Move the choice, drawn reversed across the row. The choice starts on the first row, and a column scrolls to keep the choice in view when its rows do not fit, such as below fault rows. Blank lines and a dim row such as `nothing new` cannot be chosen. A new read or visit time keeps the chosen row when it is still there. |
| h, l or the left and right arrows | The first screen, from 100 columns | Move the choice to the nearest row in the other column. From 100 columns the choice runs down the left column, then the right. |
| Enter, space or a tap | The first screen | Acts on the chosen row. A WAITING ON YOU, ACTIVE or IN REVIEW row, or its dim line, opens its details. A block's heading opens its page, a fault row page 4 and a SINCE YOU LEFT row page 2. A fold row opens its block's page with every row the fold row sums up shown, so on page 3 IDLE opens. Those rows stay shown when the page opens again, as after `+ N more` on a page. |
| Enter, space or a tap | Pages 1, 3, 5 and 6 | A tap on a heading folds or opens it, and a tap on a row opens its details. Enter or space acts on the chosen row. |
| j, k, the page keys or the wheel | Page 2 and a details page | Scroll the page. |
| Any tap, Enter, space, q or Esc | A details page | Goes back. |
| j, k, the arrow and page keys | Page 4 | Move the choice. |
| A tap on a row, then on the bottom bar | Page 4 | The tap only chooses the row; the bar at the bottom then reads `-> jump to NAME`, and a tap on it shows that session in Herdr. A failed jump shows `jump failed: REASON` on the bottom line. |
| Enter | Page 4 | Also jumps, but only after 0.7 seconds with no input, so a stray Enter after a tap does not jump. |
| f | Page 6 | Shows one project at a time, each project with a todo or draft card in turn, then all again. |
| o | Page 6 | Switches the sort between `in-progress first`, the order `card list` gives, and `needs-you first`, which puts the `you` rows on top of each group. f and o do nothing on the other pages and on the first screen, and a new board starts on `all` and `in-progress first`. |
| c | The first screen or any page | Lists the SAFE TO CLOSE sessions, each marked `close` or `park`, and ends in `+ N more` when they do not fit. The list does not change while it is open. With nothing to close or no hub running, c says so and changes nothing. |
| y | The list c opens | Once the list has been open 1 second and no key came for 0.7 seconds, closes and parks the listed sessions, from any hub, and shows its output, with a `kept` line for any it now keeps. Any other key or a tap cancels. |
| s | A todo card's details page | Reads the model a worker of the card would run on, and the page shows `reading the model` above its bottom line meanwhile. The board then asks `Start KEY in PROJECT on MODEL?`. With none or several running hubs that are not auto runs, s says so and starts nothing. When the card cannot start, the page shows the reason above its bottom line. Under `--control`, s starts nothing and says so. |
| Enter | The question s asks | Starts the worker in the folder of the one running hub that is not an auto run, as `hub start --run DIR KEY --model MODEL` does, and shows its output. Enter counts once the question has shown for 1 second and no key came for 0.7 seconds. Any other key or a tap cancels. |

| Screen | Bottom line |
| --- | --- |
| Pages 1 to 6 | `esc back  ? help` and the status. |
| A details page and a help page | `tap or q to go back` |
| A todo card's details page | `s start  tap or q to go back` |

| File in `~/.local/state/pde/hub` | What the board keeps in it |
| --- | --- |
| `board-seen` | The time of the user's latest key or tap, so the next board's SINCE YOU LEFT lists what came after that time. A visit is one stretch of the user using the board, ended by 10 quiet minutes with no key or tap. Taps while the user reads do not start a new visit. The live board writes the file at most once a minute, and once more as it quits. `--print`, `--dump`, `--control` and `--json` read that time but never write it, so an agent's look at the board does not hide news from the user. A window resize does not move the saved time. |
| `board-snapshot.json` | Each read of the live board. `--print`, `--dump` and `--control` neither save nor load it. |

| With | It prints |
| --- | --- |
| `--print` | One screen as text. |
| `--dump` | The screen's elements as one JSON line. |
| `--send 'STEP'` | The screen that follows the step, as one JSON line. |
| `--json` | One read as one JSON line. A failed `card` read of questions or cards still exits 0, with a `questions:` or `cards:` line in `problems`. |

The fields of `--json`:

| Field | Holds |
| --- | --- |
| `read_at` | The time of the read, such as `15:06`. |
| `waits` | The wait list `hub waiting` prints, each wait with its `id`, `kind`, `number`, `text`, `card`, `session`, `asked_at` and `answer_with`, which is a command or key, or for a card the step's detail. |
| `questions` | Each waiting question, newest asked first and undated last, with its `key`, `card_title`, `card_number`, `title` and `asked_on`, and split into `text`, `choices`, `recommended`, `recommended_why` and `if_no_reply`. |
| `waiting_count` | The list's length and the strip's first number. |
| `waiting_sessions` | The `name` and `why` of each session that waits in its tab. |
| `session_questions` | Each question saved with `hub ask --session`, oldest first, with its `id`, `session` and `title` and the same split parts. |
| `active` and `in_review` | The numbers the ACTIVE and IN REVIEW headings show. Each holds `count` and `limit`, `active` holds `working` too and `in_review` holds `failing`. When `card board` fails, both limits are null. |
| `events` | The five newest SINCE YOU LEFT rows over all events, each with `time` and `text`. |
| `problems` | The faults, a `questions:` or `cards:` line for a failed `card` read, and a `git:` line when git fails to check a card's branch. |
| `away_since` | The time the user went away as `away.json` saves it, such as `2026-12-14T17:51:00+00:00`, or null. |
| `cards` | Each active and in-review card, then the first 20 todo cards, ready ones first, or every todo card with `--todo`. |
| `todo` | `count`, `ready`, `queued`, which is 0 until a pickup queue exists, and `items`, the keys of the listed todo cards. `count` and `ready` cover every todo card, while `items` holds at most 20 keys, or every key with `--todo`. `ready` counts the cards whose `readiness` is `ready`. |
| `blocked_count` and `draft_count` | The blocked and the draft cards, which `cards` does not list. |
| `pending_approvals` | Each pending request with `ref`, `id`, `summary`, `session` and `time_left`. |

A todo card's facts come from `card list`, so the read adds no `card show` for one. It still reads the note of a todo card that a session, a parked record or a report names.

| Field of a card | Holds |
| --- | --- |
| `key`, `project`, `title` | The card's key, project and title. |
| `stage` | `card`'s word, such as `in-review` with a hyphen. |
| `readiness` | One of `ready`, `waiting_on`, `needs_criteria`, `in_progress`, `in_review` and `blocked_external`. |
| `waiting_on` | The key or text of `depends_on` that the card waits on, and null unless `readiness` is `waiting_on`. |
| `next` | The card's next step, worked out on each read, as one of `approve_request`, `answer_question`, `check_stalled`, `resolve_conflict`, `reapprove_card`, `review_refinement`, `review_pr`, `fix_ci`, `rebase_pr`, `wait_worker`, `start_worker`, `pick_up`, `wait_card`, `add_criteria` and `wait_external`. No read gives `reapprove_card` or `review_refinement` yet. A reader that meets a word it does not know shows it as text. |
| `next_detail` | What the step is about, such as `PR #336 fails`, `PR #336, behind`, `waits on DEMO-1` or `conflict (1 file), binary`, or null. For `review_pr` with no open pull request it is the hub's own `next:` note, which is free text. |
| `needs_owner` | True when the step is the user's. |
| `work_summary` | A worker's status line, else a todo card's first criterion, else null. |
| `merge_tree` | `behind` or `conflict (2 files)` for a card whose branch is behind the default branch or conflicts with it, else null. |

| Field of a pending request | Holds |
| --- | --- |
| `ref` | The short name `hub requests` prints, such as `A0016cd`. |
| `id` | The request's ID. |
| `summary` | The repository with the action, such as `app #20 merge`. |
| `session` | The name of the running session that filed the request, or null when no running session did. |
| `time_left` | How long until the request expires, such as `3h12m`, or null when the hub cannot read when the request last changed. |

The element ids that `--dump` and `--send` print:

| Element id | Element |
| --- | --- |
| `status` | The first screen's top line. |
| `fault:N` | A fault row. |
| `block:SLUG` | A block's heading, where SLUG is `waiting`, `since`, `active`, `review` or `queue`. The QUEUE block has only `block:queue`, since it has no rows and no fold row. |
| `SLUG:N` | A block's row. |
| `more:SLUG` | A block's fold row. |
| `chosen` | The chosen row. A tap on a row does what Enter on it does. |
| `open:SLUG` | On the bottom line, with `machine` for page 4. |
| `help` | On the bottom line. |
| `group:ready`, `group:waiting-on-dep` and `group:draft` | Page 6's headings. |
| `more:ready`, `more:waiting-on-dep` and `more:draft` | Page 6's `+ N more` rows. |
| `card:KEY` | A card's row on page 6, such as `card:DEMO-KB-007`. |
| None | Page 6's filter and sort. Read them from `lines[0]`, the top line in the JSON. |

A row the fold row sums up comes hidden, with its page's key as the step that shows it, such as `press 3`. A row scrolled off comes hidden with `press pageup` or `press pagedown`, as on the list pages.

| Exit | Line | When |
| --- | --- | --- |
| 2 | A `hub: ` line that gives the reason | With `--send`, the board cannot follow the step. |
| 3 | `no board listens; start hub board --listen` | With `--send`, no board listens. |
| 2 | An `error:` line | `--todo` without `--json`, or with `--print`, `--dump`, `--control`, `--listen` or `--send`. |

"Screens agents can see and tap" in the [README](../../README.md)
describes the element JSON and the rules every such screen follows.

### auto

| Step | Line | When |
| --- | --- | --- |
| `hub auto todo` | The todo cards | They are also written to `todo.md`. |
| `hub auto todo` | `No todo cards.` | No card is todo. |
| `hub auto check` | `run N: K cards to run` | `run.md` passed the check. |
| `hub auto approve` | `approved run N: K cards` | The user said yes and `approved.md` is saved, or the run folder already holds `approved.md` for the same `run.md`. |
| `hub auto now` | `Auto run N`, one line per card and `Questions for you: N` | Written to `brief-now.md` and printed. A card with an open question gets `(needs you)`. |
| `hub auto now` | `- KEY Q3, asked DATE TITLE` | One for each open question on a card under `## Run`. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | One line per problem | `check` found problems in `run.md`, such as no `Run tier:` line that names T1, T2 or T3. |
| 3 | `the run is not approved; start nothing` | `now` ran before the run was approved. |

`hub auto approve` asks the user to approve `run.md`. The command
checks the list as `hub auto check` does and files it with `request`, the program of
pdev, the approval gate. The user answers in the Herdr popup, on
the phone, or in a terminal with `pde-pr-approve ID`. The card
shows the run's tier and cards, as [approval](#approval) says.
After a yes, `hub approval run` writes `approved.md`, and the
command prints `approved run N: K cards`. For a new request it
first reads the board with `card list`, which can take half a
minute. It then waits up to 90 seconds for the answer, and prints
one line that starts with `hub: ` for each exit but 0:

| Exit | What happened | What to do next |
| --- | --- | --- |
| 1 | The approval program is missing, failed or was stopped. | Do what the line says. |
| 2 | `run.md` fails its check, the request was refused, or `approved.md` holds another list than `run.md`. The user was asked nothing. | Fix what the line names. |
| 3 | The user has not answered yet. | Run the command again later, or when the user says they answered. Never answer the request yourself. |
| 4 | The user said no. | Ask the user what to change in `run.md`. |
| 5 | The user said yes, but `approved.md` was not written, such as when `run.md` changed after the user was asked. | Do what the line says. |
| 6 | The write of `approved.md` was cut off. | Run the command again. |

When `request` printed the request's ID, the line for exit 3 gives
the `pde-pr-approve ID` command for a user whom no popup or phone
question reached. Nothing wakes the hub when the user answers
later, as for the rules commands.

While an answer is not read, the command keeps its request as
`approval-request.json` in the run folder, and hands it to `request`
on standard input. A rerun for the same `run.md` hands over the same
bytes and reads that answer. An edited `run.md`, and a rerun after
exit 2, 4, 5 or 6, asks the user again, so it takes no `--retry` as
the rules commands do. When the run folder holds
`approved.md`, the command asks nothing. It prints the approval
when `approved.md` ends with the text of `run.md`, and exits 2
when `run.md` was edited after the yes.

## Commands for the user's screen

### flag

| Line | When |
| --- | --- |
| `flagged NAME` | The flag wait is saved with the one line TEXT, and the pane is marked "needs you". The wait is kept in `~/.local/state/pde/hub/session-waits.json`, and `hub waiting` prints it in every hub on this PC. |
| `Marks not synced:` starts a last line | Setting the mark of every worker on this PC failed. The wait stays saved and the command exits 0, since `hub watch` sets the marks again each minute. |
| `could not set the go to list: REASON` | Setting the agent list failed. |
| `no wait saved, since the session is on another machine` | With `--machine`, which sets the mark and saves no wait. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `flag needs --why` | `--why` is missing or blank. Nothing changes. |
| 3 | `--why must be one line` | `--why` has a line break. Nothing changes. |
| 3 | `hub flag --machine needs a session name` | `--machine` with no NAME. |
| 1 | A `hub: ` line that gives the reason | `session-waits.json` cannot be read or written. A file that cannot be read is never replaced. |
| The failed step's | The reason starts `hub: saved the wait flag:NAME, but` | The wait was saved and the mark of a hub's row then failed. With `--machine` no wait is saved, so a failed mark is Herdr's own error. |

### unflag

| Line | When |
| --- | --- |
| `unflagged NAME` | The flag wait is ended, REASON is logged and the mark is cleared. |
| `NAME is gone, so no mark was cleared` | Added for a session that is gone, after its wait is ended. |
| `Marks not synced:` starts a last line | Setting the mark of every worker on this PC failed. The wait stays ended and the command exits 0, since `hub watch` sets the marks again each minute. |
| `could not set the go to list: REASON` | Setting the agent list failed. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `unflag needs --why` | `--why` is missing or blank. Nothing changes. |
| 3 | `--why must be one line` | `--why` has a line break. Nothing changes. |
| 1 | A `hub: ` line that gives the reason | `session-waits.json` cannot be read or written. A file that cannot be read is never replaced. |
| The failed step's | The reason starts `hub: ended the wait flag:NAME, but` | The wait was ended, and then clearing the mark failed. With `--machine` no wait is ended, so a failed clear is Herdr's own error. |

### alive

| Line | When |
| --- | --- |
| `42 messages, newest 14:05:09, last tool bash, working` | The session's activity. The last word is `working`, `finished` or `stopped`. |

| Exit | Line | When |
| --- | --- | --- |
| 1 | `no OpenCode session SESSION on this machine` | The database holds no such session. |
| 3 | `hub cannot read the activity of a Pi session yet` | SESSION is a Pi session, given as the absolute path of its `.jsonl` file. |
| 2 | `hub knows no program whose session IDs look like SESSION` | SESSION has neither shape. |

### go

| Line | When |
| --- | --- |
| `showing NAME` | The next hub in the sidebar is shown, or with NAME the tab of that session. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `no such session: NAME` | Herdr has no session NAME. |
| 3 | `no hub is running` | No hub is running. |

### gather

| Line | When |
| --- | --- |
| `at the top: IDS` | The hubs' workspaces, and the desk, are at the top of the sidebar. IDS are the workspace IDs. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `no hub is running` | No hub is running. |

### desk

| Step | Line | When |
| --- | --- | --- |
| `hub desk` | `made desk: board, then shell` | The `desk` workspace was missing, so it is made. |
| `hub desk` | `desk is open` | The desk is there already. |
| `hub desk add NAME` | `NAME is on the desk` | NAME's pane is the desk's last tab. |
| `hub desk rm NAME` | `NAME is off the desk` | NAME's pane is in a new workspace named NAME. |
| `hub desk move NAME N` | `NAME is at place N on the desk` | NAME is the Nth agent on the desk. |

| Exit | Line | When |
| --- | --- | --- |
| 3 | `no desk is open; hub desk makes one` | `add`, `rm` or `move` with no desk open. |
| 3 | `NAME is not on the desk` | `rm` or `move` names an agent that is not on the desk. |
| 2 | `the place must be 1 to COUNT` | `move` gets a place outside 1 to COUNT. |

### restore

| Line | When |
| --- | --- |
| `changed: NAMES` | NAMES holds each pane whose tag it changed, and `desk`. |
| `nothing changed` | It changed no tag. |
| `started the board in the desk` | With `--start-board`, after one of the two lines above. |
| `could not start the board: REASON` | With `--start-board`, when the board did not start. |
