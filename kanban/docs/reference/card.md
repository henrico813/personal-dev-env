# card reference

`card` keeps kanban cards as notes in the Obsidian vault. The code is
the Go module in `kanban/`: `main.go`, `internal/cmd` and
`internal/card`. `card --help` and `card COMMAND --help` print the
same options.

## Where cards live
---

A card is the note `500 Zettelkasten/Projects/<Project>/<KEY>
<Title>.md`. The key is the project code, a hyphen and a number of at
least three digits, such as `PDEV-516`. A plan written for a card
takes the card's key, so the two notes share a key. `card` counts a
note as a card only when its `type` field is `card`. The hub reads
a new key only when its project code has exactly four characters, as
`PDEV` has. The project code comes from a line in the project
folder's `AGENTS.md`:

```markdown
Project code: `PDEV`
```

`card` refuses to make a card in a project with no such line. It finds
the vault with `nobs vault path`; `card --vault NAME COMMAND` uses a
named vault. The shape of the key and the file name comes from the
[naming rules](#naming-rules).

## Commands
---

| Command | What it does |
| --- | --- |
| `card new PROJECT TITLE [--kind K] [--user] [--why TEXT]` | Makes a card in `draft` and prints its name. Refuses a title that breaks a [title rule](#title-rules). |
| `card new PROJECT --from FILE [--user] [--why TEXT]` | Makes a card in `draft` with the title, kind and section text from FILE, laid out as `card new --help` shows. FILE may fill the Appendix with `### Agent Notes on SECTION` parts, but not Notes, the user's own text. Refuses any other heading, a repeated heading, and text before the first heading, so no line is lost. |
| `card new PROJECT TITLE --adopt STAGE --user [--why TEXT] [--session [AGENT]]` | Makes a card straight in `active`, `in-review` or `blocked`, for work already under way. `blocked` needs `--why`. `--session` also records the agent's session, as `card link --session` does, but skips its check for a session on another card. |
| `card research PROJECT (TITLE \| --from FILE) [--why TEXT] [--session [AGENT]]` | Makes a `research` card straight in `active`, for research the user asked for, and prints its name. Fixes a title that breaks a [title rule](#title-rules) instead of refusing it. FILE takes the `card new --from` layout, and its kind is always research. `--session` records the agent's session, as with `--adopt`. |
| `card list [--stage S] [--project P] [--kind K] [--tabs \| --json]` | Prints one line per card: card key, stage, kind and title, in stage order. A long line is cut to 60 characters. With `--tabs`, each line holds the card key, stage, kind, project folder and whole title, split by tabs, for scripts such as `dream`. With `--json`, see [JSON output](#json-output). |
| `card board [--json]` | Prints the count per stage, active and in-review each against its limit, and the in-review cards by `stage_date`, oldest first. When a card is blocked, it also prints their count and the oldest wait, and lists them, longest wait first, with days waited and the reason. See [Board](#board). |
| `card show KEY [--section S] [--json]` | Prints the whole card, or one section with its items numbered from 1. S is any `##` heading of the card in any case, such as `"open questions"`. A section from [Sections](#sections) that the card lacks prints its heading alone. |
| `card outline KEY [--json]` | Prints each `##` and `###` heading with the lines its part covers. See [Sections](#sections). |
| `card grep PATTERN [--section S] [--stage S] [--project P] [--kind K] [--json]` | Prints each line that matches a regular expression, in any case, as `KEY Section: line`. Patterns are Go regular expressions (RE2), which have no lookbehind or backreferences. Exits 1 when nothing matches. |
| `card move KEY STAGE [--user] [--why TEXT]` | Moves a card, sets `stage_date` to today and adds a Log line. |
| `card move KEY active --session [AGENT]` | Starts a card and records the worker's session in the same write. |
| `card note KEY TEXT` | Adds a dated note to the Log. |
| `card add KEY SECTION TEXT` | Adds a bullet to Context, Open Questions or Decisions, or a `- [ ]` item to Acceptance Criteria. In Open Questions the bullet gets the next Q number and today's date, as [Open questions](#open-questions) shows. |
| `card attach KEY FILE` | Copies FILE to `attachments/<KEY> <file name>` in the card's project folder and adds a `![[...]]` line to Context. Refuses a missing file and never overwrites an attachment. |
| `card edit KEY SECTION N TEXT` | Replaces the words of item N, as `card show KEY --section SECTION` numbers it. In Open Questions, N can also be the item's Q number, such as `Q3`, and the item keeps its `Q3 asked DATE: ` head. A checkbox or bullet stays, with its tick. Logs the old words. |
| `card edit KEY SECTION N --remove` | Removes item N and logs its words. |
| `card edit KEY SECTION N --tick` or `--untick` | Ticks or unticks item N's checkbox and keeps its words. Refuses an item with no checkbox or a box already in that state. Logs the item's words. |
| `card set KEY title VALUE` | Changes the title heading and renames the file. Refuses a title that breaks a [title rule](#title-rules). |
| `card set KEY kind VALUE` | Changes the kind. |
| `card set KEY --depends-on KEYS` | Replaces `depends_on` with KEYS, the cards KEY waits for. KEYS is a list of card keys split by commas or spaces, such as `DEMO-1,DEMO-2`. `card set` writes each key in upper case and keeps a repeated key once. An empty KEYS removes the field. `card set` does not look the keys up; `card check` reports a key that names no card and a card that depends on itself. |
| `card set KEY --from FILE` | Replaces the card's Context and Acceptance Criteria with FILE's, in one write, and adds one Log line. FILE has the layout `card new --from` reads and must hold both sections. The title, the kind and every other section but Log stay as they were. |
| `card link KEY PLAN` | Adds `[[PLAN]]` to `plans`. |
| `card link KEY URL` | Adds a pull request URL to `prs`. |
| `card link KEY --session [AGENT]` | Adds a Herdr agent's session to `sessions` and logs it. Without AGENT, it uses the agent in the current pane. Refuses a session already on another card, unless this card holds it too. A session that serves a second card, such as a merge worker's, logs its work there with `card note KEY2 TEXT` instead. |
| `card merged URL` | Moves each open card whose `prs` holds URL to `done`, or logs why it stays. See [Moves](#moves). |
| `card delete KEY --user` | Deletes the note. Use `dropped` instead to keep a record. |
| `card check [--json]` | Lists cards with a broken layout, an unknown stage or kind, a key two cards share, a note with a card name and a `stage` field but no `type`, a session two cards share, a `depends_on` key that names no card, a card whose `depends_on` keys lead back to itself, or an open card whose title breaks a [title rule](#title-rules). Exits 1 when it finds one. |
| `card name RULE VALUE...` | Prints the name a naming rule makes. The VALUEs fill the rule's fields in order, and the last field takes the rest: `card name branch feat retry uploads` prints `feat/retry-uploads`. Refuses a name the rule would not read back, such as one with an unknown branch type. Needs no vault. |
| `card template` | Prints the Obsidian template, `001.09 Zettel-Kanban.md`. |

`--user` records that the user decided. The tool cannot tell who
types, so an agent passes it only when the user said so.

A read on the vault's network share can hang. When a command looks
for cards, it gives each note 5 seconds, then goes on without it and
prints `card: skipped "PATH": no answer in 5s` on stderr. After 3 such
notes the command fails, since the whole share likely gives no answer.
`card show KEY` and the other commands that take one KEY fail when
that card's note gave no answer, and name the note. Only this search
is guarded. A command that changes a card, such as `card move`, then
reads and writes that card's note itself, and can still hang on it.

An **item** of a section is a line that is not blank or indented,
with the indented lines right after it. `card edit` refuses an item
that changed since `card` read the card, so a hand edit is never
replaced by mistake. Replacing or ticking keeps the item's indented
lines; `--remove` removes the item with them. A TEXT of two or more
lines puts its later lines right under the first, above the item's own
indented lines. Each later line must start with two spaces and hold
text, since a blank or unindented line would end the item. `card edit` refuses a TEXT that
breaks this rule, or whose first line is blank, and leaves the card
unchanged. `card edit` takes no Log items, though each edit adds a
note line to the Log.

`new`, `move`, `edit` and plain notes need an author for the Log.
`--by NAME` gives one; otherwise `card` uses the name of the Herdr
agent in its pane. With neither, `card` stops. The user passes
`--by user`.
`card merged` needs neither; its Log lines name `card merged`.

`--session AGENT` takes a Herdr agent name or pane. `card` reads the
agent's kind and session id from `herdr agent get AGENT`, such as
`opencode ses_e4dc27c20ffeJkm3JZ8dwLh7rW`. A session already in
`sessions` is not added or logged again.

## Stages
---

| Stage | Meaning |
| --- | --- |
| `draft` | Context and Acceptance Criteria are still being written. |
| `todo` | The user or an agent released it; it waits for a free work slot. |
| `active` | A worker plans and builds it, or does the research. |
| `in-review` | The worker finished; it waits for the user to accept. |
| `blocked` | It waits only on people outside the team, such as another team's reviewers. It has no limit. |
| `done` | The user accepted it. Final; follow-up work gets a new card. |
| `dropped` | The user decided not to do it. |

## Moves
---

| Move | Who | Needs |
| --- | --- | --- |
| new card -> `draft` | user or staff | |
| `draft` -> `todo` | user or staff | an Acceptance Criteria checkbox and a title that passes the [title rules](#title-rules) |
| `todo` -> `draft` | user or staff | |
| `todo` -> `active` | staff; the user past the active limit | a free slot, unless `--user` |
| `active` -> `todo` | staff | work paused; `--why` names its handoff; a title that passes the [title rules](#title-rules) |
| `active` -> `draft` | user | |
| `active` -> `in-review` | staff; the user past the in-review limit | a free slot, unless `--user` |
| `in-review` -> `active` | user | |
| `in-review` -> `done` | user | |
| `active` or `in-review` -> `blocked` | staff | `--why` naming who it waits on |
| `blocked` -> `in-review` | staff | |
| `blocked` -> `active` | staff; the user past the active limit | a free slot, unless `--user` |
| `blocked` -> `done` | user | |
| any but `done` -> `dropped` | user | |
| `dropped` -> `draft` | user | |
| new card -> `active` or `in-review` | user, by adoption | |
| new `research` card -> `active` | staff, with `card research` | |
| new card -> `blocked` | user, by adoption | `--why` naming who it waits on |

"user" moves need `--user`. "staff" moves are the staff agent's,
and `card` makes them without `--user`. The user can make a staff
move too, with `--user`, so the Log says the user decided. When no
single move reaches the stage, `card move` makes the shortest chain
of moves the caller may make, through `draft`, `todo`, `active`
and `in-review`, with one Log line each. So `active` -> `done`
with `--user` goes through `in-review`. Each move in the chain is
checked on its own, and a refused one stops the chain before the
card changes. When only the user can finish the chain, an agent's
move is refused with the move it can make, such as
`card move KEY in-review`. A stage no chain reaches, such as any
stage after `done`, is refused. Only `draft` -> `todo` needs a
checkbox, so paused work with no criteria can still go back to
`todo`. The **limits** are 16 cards in `active` and 12 in `in-review`,
each counted across every project. `blocked` cards count against
neither. Research cards run in the background, so they move into
`active` with no limit check and do not count toward its limit. The
in-review limit counts them. Adoption skips the limits and the
Acceptance Criteria check.

`card merged URL` runs after a merge the user approved, so it moves
cards to `done` as the user's move. It looks at each open card whose
`prs` holds URL. Two spellings of one pull request match, such as
`http` against `https`, or a URL ending in `/files`. A card moves
only when every Acceptance Criteria box is ticked and gh, the GitHub
CLI, says each other pull request in `prs` merged. It moves along
the chain `card move --user` takes, so `active` goes through
`in-review`. Otherwise the card keeps its stage, and a Log note says
what holds it; a rerun for the same merge adds no second note. When
gh fails or a card cannot be written, it leaves that card unchanged,
goes on to the next and exits 1. A pull request counts only when its
URL is in `prs`, which `card link KEY URL` adds; nothing adds it when
the pull request opens.

## Title rules
---

A title reads like a commit title, with no label or key. `card`
checks the title alone, without the card's own key.

| Rule | Fails when |
| --- | --- |
| T1 length | The title is over 50 characters. |
| T2 label | One of the first three words ends in `:`, such as `Board:`. |
| T3 key | A word is a card or plan key in any case, such as `DEMO-104`, `DEMO-41` or `ISO-8601`. |
| T4 form | The title starts with a lower-case letter, ends with a period, or holds a character Obsidian refuses in file names: `\ / : * ? " < > \| # ^ [ ]`. A label's colon counts for T2 only. |

`card new` and `card set KEY title` refuse a title that breaks a
rule, and list every broken rule at once:

```text
card: title refused:
  T1 length: 53 characters, at most 50
  T2 label: "Board:"
Write it as a commit title of at most 50 characters, such as "Retry failed uploads".
```

`card research` fixes such a title instead: it drops refused
characters, splits a key such as `GPT-4` into `GPT 4`, starts the
title with a capital, and cuts it at a word to 50 characters.

When a title passes, `card new` and `card set` print only the card's
name. `card check` lists every broken rule of each card not in `done`
or `dropped`. Each move into `todo` refuses a title that breaks a
rule, also when it is one step of a chain. `--user` skips no rule.

## Board
---

`card board` fits each line in 40 columns, for a phone. The hub
reads the limits line, the `blocked` line and the `BLOCKED` list,
so their words stay as shown:

```text
draft 4  todo 2  active 3
in-review 2  blocked 2
done 9  dropped 1
active 3 of 16, in-review 2 of 12
blocked 2, oldest 8 days

IN-REVIEW, oldest first (2)
- DEMO-101 2026-11-02
  Fix the docs
- DEMO-102 2026-11-10
  Speed up search

BLOCKED, oldest first (2)
- DEMO-103 8 days
  Retry failed uploads
  platform team's review
- DEMO-109 1 day
  Add a cache
  security sign-off
```

Days are whole days since `stage_date`. The third line of a
blocked card is the `--why` of its newest move into the
stage, left out when there is none. The `blocked` line and
list appear only when a card is in the stage.

## JSON output
---

`--json` on `card list`, `card show`, `card board`, `card check`,
`card grep` and `card outline` prints indented JSON for scripts.
Titles and problem lines are never cut, and exit codes stay the same.

Each card is an object like this:

```json
{
  "key": "DEMO-41",
  "title": "Retry failed uploads",
  "stage": "active",
  "kind": "build",
  "project": "Demo",
  "stage_date": "2026-11-06",
  "plans": [],
  "prs": [],
  "sessions": ["opencode ses_abc"],
  "open_questions": [
    {
      "number": 3,
      "asked": "2026-11-25",
      "text": "Which bucket?",
      "lines": ["- A. The old one.", "Recommended: A"]
    }
  ],
  "has_criteria": true,
  "first_criterion": "A failed upload retries.",
  "depends_on": ["DEMO-12"],
  "criteria_sha256": "5e1f…",
  "merge_wait": ""
}
```

`open_questions` lists the items under Open Questions in card order,
each with its Q number, the day it was asked or `null`, the words of
its first line after the `Q3 asked DATE: ` head, and its later lines
without their indent.

`has_criteria` is true when Acceptance Criteria has at least one
checkbox with words, ticked or not, which is what the move from
`draft` to `todo` asks for. A card adopted into `active` and then
moved back to `todo` can have none. `first_criterion` is the first
such checkbox's words, or empty. `depends_on` lists the card keys in
the card's `depends_on` frontmatter field, and is `[]` on a card
without it. `criteria_sha256` is the SHA-256, as 64 lower-case hex
characters, of `## Context`, the Context text,
`## Acceptance Criteria` and the Acceptance Criteria text, each on
its own lines and each text without the blank lines around it. It
changes when the words of either section change, a ticked box
included. It never changes with the Log or with a blank line at a
section's start or end. `card` ends a section at the next line that
starts with `# ` or `## `, even inside a code block, so these facts
leave out the text after such a line. Every card object carries
these four fields, in `card list`, `card show` and `card board`.

`merge_wait` says why the newest `card merged` left an open card in
its stage, such as `"3 unticked in Acceptance Criteria"`. It is `""`
for a card no merge left open, and for a done or dropped card. A
`next:` note newer than that merge also makes it `""`, since the note
hands the card to the user.

| Command | JSON |
| --- | --- |
| `card list --json` | A list of card objects, in the same order and with the same filters as the text. After them, each note that gave no answer adds an object with only `key`, `project` and `skipped`, the note's path. The stage and kind filters keep these, since the stage is unknown. |
| `card show KEY --json` | One card object plus `sections`, which maps each section name to its text: the seven layout sections, then each other `##` heading of the card in file order. A section the card lacks maps to `""`. With `--section S`, `sections` holds only S. |
| `card board --json` | `counts` per stage, `limits` for `active` and `in-review`, an `in-review` list of card objects oldest first, and a `blocked` list of card objects, longest wait first, each with `days` and `reason`. |
| `card check --json` | `cards`, the number of cards read, and `problems`, one line per problem as the text prints it. |
| `card grep PATTERN --json` | `matches`, a list of `key` (the card key), `section` and `line` for each matching line, then `match_count` and `card_count`. Still exits 1 when nothing matches. |
| `card outline KEY --json` | `key`, the card key, and `headings`, a list of `heading`, `level`, `start` and `end` for each `##` and `###` heading, with the line range the text prints. |

## Open questions
---

`card add KEY "Open Questions" TEXT` writes
`- Q4 asked 2026-11-25: TEXT`. Q4 is one more than the highest Q
number in Open Questions and Decisions, where `hub answer` keeps an
answered item's `Q3 asked DATE: ` head. So a number names one
question on the card for good: it stays with its item even when an
item above it is removed, and no later question gets it once the
item is answered. Each `card add` or `card edit` in Open Questions
first stamps each item typed by hand without a number, as
`- Q2: words`. Until then such an item shows the next number after
the highest written one in Open Questions, in card order. Use the Q
number with `card edit KEY "Open Questions" Q4 --remove`.

## Frontmatter
---

```yaml
tags:
  - "#Kanban"
type: card
stage: draft
stage_date: 2026-11-06
template_version: 2
project: DevEnv
kind: build
date_created: 2026-11-06
plans: []
prs: []
sessions: []
topics:
  - "[[DevEnv]]"
```

| Field | Meaning |
| --- | --- |
| `tags` | `#Kanban`; the board finds cards by it. |
| `type` | Always `card`. |
| `stage` | One of the stages above. |
| `stage_date` | The day of the last move, or of creation. The board sorts by it. |
| `template_version` | The layout version, now 2. Cards made before it have 1; see [Sections](#sections). |
| `project` | The project folder name. |
| `kind` | `build` ends in a change to code, config or the running setup; `research` ends in a document or a decision. |
| `date_created` | The day the card was made. |
| `plans` | Links to plan notes, added by `card link`. |
| `prs` | Pull request URLs, added by `card link`. |
| `sessions` | The agent sessions that worked on the card, as `KIND SESSION_ID`, added by `--session`. |
| `depends_on` | The keys of the cards that must be done before this one starts, written by `card set KEY --depends-on KEYS`. `card` only stores and checks the keys. List items must be indented, as Obsidian and `card` write them; `card` reads no item that starts at the line's first column. Only a card that waits for another has this field, so the sample above leaves it out. |
| `topics` | A link to the project, and any other topics. |

The key has no field. `card` reads it from the file name, and the
title heading repeats it. `card` changes only the fields a command
names and keeps every other line, including fields added by hand.

## Sections
---

A card has these sections, in this order. A new card has the headings
only, with no hint or placeholder text.

| Section | What it holds |
| --- | --- |
| Context | Why does this work matter? State the problem in a few short lines. |
| Acceptance Criteria | What must be true for this issue to be considered complete? Each item is an observable, verifiable condition; relevant tests and validation pass. |
| Open Questions | What remains unresolved that could affect the implementation or outcome? |
| Decisions | Record significant decisions made while working on this issue, including rationale when useful. |
| Notes | The user's own free text. Agents never write here. |
| Log | Record meaningful progress, findings, and milestones that future contributors need to understand. |
| Appendix | Agent notes only, as one `### Agent Notes on SECTION` part for each section they expand, such as `### Agent Notes on Context`. |

Each acceptance criterion is a checkbox line, and the last one is
usually the tests:

```markdown
- [ ] <observable, verifiable condition>
- [ ] Relevant tests and validation pass.
```

A card moves to `todo` only when Acceptance Criteria holds at least
one checkbox line. `card add KEY "Acceptance Criteria" TEXT` adds one
as `- [ ] TEXT`.

`card add` and `card edit` take Context, Acceptance Criteria, Open
Questions and Decisions. Only `card` writes the Log.

`card outline KEY` prints each `##` and `###` heading with the lines
its part covers, counted from 1 as `sed -n` counts them. A part runs
to the next heading of its level or higher, so the Appendix covers
its Agent Notes parts:

```text
21-23     ## Context
24-28     ## Acceptance Criteria
29-31     ## Open Questions
32-34     ## Decisions
35-37     ## Notes
38-42     ## Log
43-48     ## Appendix
46-48       ### Agent Notes on Context
```

`sed -n '46,48p'` on the card's file then prints that Agent Notes
part.

Cards made with `template_version: 1` have no Notes or Appendix
section. `card` reads a missing section as empty, and `card check`
does not report it.

## Log lines
---

Each line starts with `- YYYY-MM-DD`. Text in brackets is optional.
`card` adds each line at the end of the Log section, above the
Appendix.

| Written by | Form |
| --- | --- |
| `card new` | `draft: by NAME [for the user][. WHY]` |
| `card new --adopt` | `STAGE: adopted by NAME for the user[. WHY]` |
| `card research` | `active: research card by NAME[. WHY]` |
| `card move` | `STAGE: by NAME [for the user][. WHY]` |
| `card note` | `note (NAME): TEXT` |
| `card merged` | `STAGE: by card merged for the user[. URL merged]` |
| `card merged`, card stays | `note (card merged): URL merged, but the card stays STAGE: REASONS` |
| `card edit` | `note (NAME): replaced SECTION item N, was "OLD"` or `note (NAME): removed SECTION item N, "OLD"` |
| `card edit --tick` or `--untick` | `note (NAME): ticked SECTION item N, "WORDS"` or `note (NAME): unticked SECTION item N, "WORDS"` |
| `--session` | `session: NAME (KIND SESSION_ID)` |
| the Obsidian template | `draft: by the user in Obsidian` |

Cards made before these forms existed start with
`draft: created by NAME`.

## Writes
---

The vault is on a network drive with sync. `card` writes a note only
when its text changes. It writes `.<KEY>.tmp` in the same folder and
renames it over the note. If the note changed since `card` read it,
such as a save in Obsidian, `card` reads it again and redoes its
change once, then stops. `card new` picks the next number while it
holds the lock `~/.local/state/card/new.lock`. The number is one more
than the highest number of any card or plan with the project code, old
keys included. `card` looks for them in every folder under Projects.
The Obsidian template takes no lock, so `card check` finds
a key two cards share.

## Naming rules
---

`card` makes and reads names with the rules in `names.toml`. It reads
`$PDE_NAMES_FILE` when set, else `~/.config/pde/names.toml`, which
`pde-installer install` puts there.
With no file, every command stops with
`no naming rules at ~/.config/pde/names.toml: run pde-installer install`.

Each rule has a `make` template, such as `{key|lower}-{role}`, and a
`parse` pattern that reads a name back:

```toml
[agent]
make = "{key|lower}-{role}"
parse = '^(?P<key>[a-z][a-z0-9]*-[0-9]{3,})-(?P<role>[a-z0-9-]+)$'
```

`card name agent PDEV-516 build` fills that template and prints
`pdev-516-build`.

`card name RULE` takes the rules `card_key`, `card_file`, `plan_file`,
`branch`, `commit_title`, `agent`, `hub` and `review_agent`. The
comments at the top of `names.toml` give the filters, the limits on
patterns, and the step after changing `card_key` or `card_file`.
`card` reads only `version = 1`.
