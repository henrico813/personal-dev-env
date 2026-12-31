# hub dictionary

This page lists the words of the `hub` command, its code and its docs.
Each word has one meaning here. When code, a doc or a skill uses a word
in another way, this page is right and the other text is wrong.

Add a word here in the same pull request that adds it to the code.

## Programs

| Word | Means |
| --- | --- |
| `hub` | The Rust program that the hub and every worker run. |
| Herdr | The terminal workspace manager the user runs agent sessions in. It has workspaces, tabs, panes and a sidebar. |
| Moshi | The phone app the user reads Herdr through. Its cards are about 37 columns wide. |
| `card` | The program that keeps kanban cards in the vault. `hub` calls it and never edits a card file itself. |
| pde-gh-write | The tool through which agents change pull requests. The user approves each request. |
| agent program | A program that runs one agent session, such as OpenCode or Pi. |
| external system | A program or file that `hub` only calls or reads, such as Herdr, `card` and git. |
| skill | A Markdown instruction file an agent loads. |

## Capabilities

A capability is one thing the hub does for the user. Each has one
folder under `src/` and one folder under `src/commands/`.

| Word | Means |
| --- | --- |
| sessions | Starting, launching, tracking, parking, handing off and closing agent sessions in Herdr. |
| messages | Text between the hub and its workers: messages, held messages, reports and notes. |
| watch | The watchers, which check jobs and events, notice what needs the hub or the user and wake them. |
| decisions | What waits on the user, and what the user decided: questions, the brief, picks, rules, approval requests and proposals. |
| presence | Whether the user is away or back. |
| auto | Auto runs, which build approved cards without the user. |
| board | The full-screen view of cards, questions, pull requests and sessions. |
| layout | The Herdr sidebar, the user's desk and the "needs you" mark. |
| history | What happened in past sessions: what the user typed, transcripts, model use and last week's message count. |
| gate | The checks and card review a card passes before in-review: `hub gate`. |

## Code

| Word | Means |
| --- | --- |
| commands layer | `src/commands/`. One file per command, which reads the command's flags and calls the work in a capability folder. Only the programs, `src/main.rs` and `src/bin/docs.rs`, call it. |
| capability folder | The folder under `src/` that does one capability's work, such as `src/sessions/`. |
| command file | One file in the commands layer, such as `src/commands/sessions/park.rs`. It reads one command's flags and help. |
| work file | A file in a capability folder, such as `src/sessions/closing.rs`. It does the work that command files call. |
| `shared/` | What every capability uses, such as errors, tools, the run folder, the event log and parked records. |
| `external/` | One module per external system that capabilities share, such as Herdr, `card` and git. |
| `Tools` | The bundle of external systems a command gets, so tests can swap them. |
| `Outcome` | What a command returns when it did its work: the lines to print. The program then exits 0. |
| double | An in-memory stand-in for an external system in tests. |
| `Invocation` | What `main.rs` reads from outside the program for one command, such as the tools, the clock, `HUB_RUN`, the home folder and standard input. Each command's `run` gets it, and tests build one with doubles. |
| behavior test | A test in `tests/hub/`, at the path of the code it tests: `src/commands/sessions/park.rs` is tested in `tests/hub/commands/sessions/park.rs`. |
| generated page | A reference page that `make docs` writes from the code. Nobody edits one by hand. |
| drift test | A test in `tests/drift/` that fails when a doc no longer matches the code, such as a generated page or the `hub --help` list. |
| repo map | `docs/reference/repomap.md`, a generated page with a tree of every source file under `src/` and its one-line summary. |
| one-line summary | The first sentence of a file's `//!` comment, at most 60 characters. The repo map shows it after the file's name. |

## Sessions

| Word | Means |
| --- | --- |
| session | One named Herdr agent, or a parked one. |
| hub | The one Herdr session that other sessions report to. It starts workers for cards, reads their reports and passes questions to the user. |
| front hub | The hub the user talks to. |
| auto hub | The hub of an auto run, named `auto-hub-<n>`. |
| worker | A session that builds one card. `hub start` starts one, and any session that runs `hub gate verify` becomes one. So does a session whose name starts with the card's key when it sends a report with no review block, unless it is a card review session such as `demo-12-review-1`. |
| running | Said of a session that Herdr lists now. |
| handoff | A hub's takeover by a new hub, at about 150K tokens of context. `hub handoff` starts the next hub. |
| old hub | The hub that a handoff or `hub adopt` replaces. |
| successor | The session that takes over another session's work. A worker starts its own with `hub launch --successor`. |
| session review | A `review-<old hub>` session that reviews a hub after its handoff or adoption. |
| desk | The user's own Herdr workspace, which holds the board and a shell. The hub never closes or parks a session there. |
| mark | A Herdr pane label that says "needs you". `hub flag` sets it. |

## Lifecycle

| Word | Means |
| --- | --- |
| lifecycle state | The state `hub status` works out for each session from its facts. There are seven: working, hub (waits on the hub), flagged (waits on the user), kept, to-close, to-park and parked. In code, `Lifecycle::WaitsOnHub` shows as hub and `WaitsOnUser` as flagged. |
| lifecycle rule | One of the ten numbered rules in `sessions/lifecycle.rs` that decide a state. The first rule that matches wins. Write "lifecycle rule 6", never "rule 6". |
| finished | Said of a session whose work is done and on which nothing waits. |
| kept | The state of a finished session that stays open for a stated reason, its kept reason, such as `unsaved files`. |
| parked | The state of a session whose tab is closed and whose session ID is kept, so it can reopen. |
| parked record | The file that lets a parked session reopen. |
| tidy pass | The step that closes to-close sessions and parks to-park ones. |
| problem line | A line about a fact the hub could not read. While one shows, the tidy pass changes nothing. |

## The run folder

| Word | Means |
| --- | --- |
| run folder | One hub's folder of reports, notes, messages and logs, such as `~/.local/state/herdr-hub.5CNSal/`. In code, a bare "run" means a run folder. |
| state folder | The machine-wide folder `~/.local/state/pde`, which holds what every run shares, such as the question numbers. |
| report | A file `report-<name>.md` that a worker writes with `hub report`. `hub read` prints it and renames it `report-<name>.<HHMM>.read`. |
| end brief | The report an auto hub writes when its run ends. |
| `notes.md` | The hub's log, one line per entry. |
| `rules.md` | The user's standing rules, one line each. |
| event log | `events.jsonl`, one JSON line per thing `hub` did. |
| memory | What the hub remembers, folded from the event log. |
| message | Text the hub sends a session with `hub send`. Each is one file in `sends/`. |
| held | Said of a message that waits until its session can take it. |
| unsure | Said of a message that may have arrived. |
| not sent | Said of a message that did not arrive. |

## Watch

| Word | Means |
| --- | --- |
| `hub next` | The hub's own watcher. It waits, prints one line about the next thing it sees, and ends, so its end starts the hub's next turn. |
| watcher | The one `hub next` that runs for a run folder. |
| news | One fact `hub next` prints a line about, such as a report. |
| minute pass | The slow check in `hub next`, at most once a minute. |
| `hub watch` | One program per machine, outside every chat. It prods idle workers, runs scheduled jobs and marks blocked sessions. |
| job | A scheduled command in `~/.config/pde/hub-jobs.toml` that `hub watch` runs. |
| idle | Said of a worker that sits without working. |
| prod | A line `hub watch` has Herdr type into a worker's pane. |
| handoff ask | The one message asking an idle session past 150K context to hand off. |
| stall | Said only of an approved auto run that went quiet, or of an active card at its correction limit. A worker is idle, never stalled. `hub --help` still says `hub watch` catches "stalled workers", which means idle ones. |
| `hub wait` | A worker's command that ends its turn until a long job ends. |

## Decisions

| Word | Means |
| --- | --- |
| card | A kanban note in the vault for one piece of work. Its stage is draft, todo, active, in-review, blocked, done or dropped. |
| board line | The line of card counts in `hub status` and `hub brief`. |
| wait list | The one ordered list of everything that waits on the user, such as open questions, approval requests and flagged sessions. `hub waiting` prints it. Each item is a wait. |
| open question | An item under Open Questions on a todo, active, in-review or blocked card. `hub ask` adds one, and `hub waiting` lists them. |
| question number | The Q1 to Q9 number `hub waiting` gives an open question, shared by every hub on the PC. |
| asker | The session that asked a question. |
| pick | An open question whose work goes on with its recommended choice until the user answers. `hub picks` numbers picks P1 to P9. |
| groomer | A model session that reads one project's goals and draft cards and suggests new cards and changes to drafts. `hub groom` starts it and gives it only tools that read. |
| proposal | One suggestion of the groomer that passed the proposal rules: a refinement, which suggests changes to a draft and keeps the user's words, or a new card. It waits in the state folder until the user decides it, and is stale once its draft changed or left the draft stage. |
| proposal rule | One of the checks `hub groom` runs on each item of the groomer's reply, such as `proposal.target`. An item that breaks one is not saved. Write "proposal rule", never "rule". |
| rule | One line of `rules.md`, a standing decision. `hub rules` changes one only after the user approves. |
| approval request | A saved action, such as a pull request merge, that waits for the user's approval. `hub requests` lists them. |
| brief | `hub brief`, everything that waits on the user. |

## Presence

| Word | Means |
| --- | --- |
| away | Said of the user after `hub away`, until `hub back`. Every hub on the PC reads it from `away.json` in the state folder. |
| back | Said of the user after `hub back`. |

## Auto runs

| Word | Means |
| --- | --- |
| run list | The cards the user approved to be built together, in the auto run's `approved.md`. |
| auto run | A hub with its own run folder that builds a run list without the user. Never shortened to "run", since a bare "run" means a run folder. |

## Board

| Word | Means |
| --- | --- |
| board | `hub board`, the full-screen view. |
| board reading | One read of cards, questions, sessions and events, taken at one moment. In code, `BoardReading`. |
| page | One of the board's six views, opened with keys 1 to 6. The code also says panel. |
| group | One of the board's lists on a page, such as WAITING ON YOU. |
| item | One line of a board group. |
| SINCE YOU LEFT | The block of the board's first screen that lists what happened since the user's last key or tap on the board. It does not read presence. |
| element | One thing on a board page an agent can see and tap, with a fixed `id`. |
| jump bar | A row on the sessions page that names the chosen session. A tap on it moves Herdr to that session. |

## History

| Word | Means |
| --- | --- |
| transcript | One session's messages as JSON, from `hub transcript`. |
| model step | One reply of a model, with its tokens, as `hub usage` lists. |

## Gate

| Word | Means |
| --- | --- |
| gate | What `hub gate promote` checks before it moves an active card to in-review. A project with no check profile has no gate. `card move` by hand is never gated. |
| gate rule | One of the seven checks of the gate that `hub gate check` prints, such as `gate.checks`. Promote refuses a card that breaks one of the first five: `gate.clean`, `gate.checks`, `gate.review`, `gate.reviewer` and `gate.answer`. `gate.rounds` and `gate.progress` refuse nothing; they end the fix loop. Write "gate rule", never "rule". |
| check profile | A project's `checks` list, and its `check_timeout`, in `~/.config/pde/hub-factory.toml`. `hub gate verify` runs each check. |
| gate record | One card's file in `~/.local/state/pde/hub/gates/`: its workers, the newest verify and card review, and its correction rounds. |
| tree hash | The git hash of a commit's files. The gate compares the tree hash of `HEAD` with the ones its checks and card review saw. |
| card review | A review of a card's code by a reviewer, saved with `hub gate review` from the reviewer's newest report with a review block. Not a session review. |
| reviewer | A session that sends a card review. It is never one of the card's workers. |
| correction round | One card review that asks for changes. |
| correction limit | Reached at `MAX_CORRECTION_ROUNDS` (two) change requests, or at a change request whose tree hash, `p0` and `p1` equal the review before it. The card then waits for the user, and `hub gate reset` starts the rounds again. |
| promote | To move an active card to in-review through `hub gate promote`. |
| override | A promote that skips the gate rules with `--override-reason REASON`, which a card note records. |
