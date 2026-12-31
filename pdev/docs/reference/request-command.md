# The request Command and Adapter Messages

The `request` command asks you before an agent changes a registered
tool. Each tool has an adapter, a program named in a registry file. The
adapter builds the card you approve, then makes the change.
[Add an approval adapter](../how-to/add-an-approval-adapter.md) walks
through one.

Every tool is registered the same way. GitHub is one registered tool:
the installer writes the registry file of `github`, and
`pde-gh approval-adapter` is its adapter program. `pde-gh-write` files a
pull request write from a `gh pr` command line; its exit codes are in
[pde-gh-write exit codes](requests.md#pde-gh-write-exit-codes).

## Commands

| Command | Behavior |
|---|---|
| `request TOOL ACTION FILE` | Read FILE once, have TOOL's adapter prepare it, save the request, wait up to 90 seconds for an answer, and run it once approved |
| `request --retry TOOL ACTION FILE` | The same, but if the saved request's run failed and changed nothing, it asks you again. For any other request, the command acts as it does without `--retry` |

Any other argument list prints
`usage: request [--retry] TOOL ACTION FILE` and exits 2. `request` has
no runner mode, so `request --pde-runner ID` prints the usage line and
exits 2.

With each new request, `request` starts the `pde-pr-approve` installed
beside it as the runner, which the process list shows as
`pde-pr-approve --pde-runner ID`. The runner is the same program for
every tool; [Runner](requests.md#runner) describes it. It runs the
change when you say yes after `request` stopped waiting.

`ACTION` is any word the adapter knows, such as `create-issue`; pdev
passes it on. A command with the same tool, action, request file bytes
and folder finds the same saved request, so an edited request file makes
a new request. Until 4 hours after the request's last change, rerunning
the exact command reads its result. After that, the same command asks
you again, and a second yes runs the change again. You answer a request
of any tool the same way: in the Herdr popup, with `pde-pr-approve ID`,
or on the phone when the card asks for the phone question.

## Exit Codes

| Code | Meaning |
|---|---|
| `0` | The change ran, now or in an earlier run; the adapter's output follows on standard output |
| `1` | pdev or the adapter failed. Causes include a tool no registry file names, two registry files for one tool, a registry file that is not JSON or holds a bad tool name, a `program` that is not an executable absolute path, a failed prepare, a card that breaks the card rules below, a saved payload that no longer matches its hash, and a registry that no longer names the program that prepared the request. A failed prepare saves nothing |
| `2` | Refused: bad arguments, an unreadable request file, a request file that is not JSON, or the adapter refused |
| `3` | No answer within 90 seconds. The runner, `pde-pr-approve --pde-runner ID`, runs the change once you approve, and a rerun reads the result |
| `4` | The request was declined |
| `5` | The run failed and the adapter says the tool did not change; its output follows, and `--retry` asks again |
| `6` | The run was cut off, or failed without `unchanged`, so the tool may have changed. Check the tool by hand. Reruns do not run it again until the request expires |

What the adapter prints to standard error passes through to the
agent. When the runner runs the change, no one sees that text.
`request` also writes these status lines to standard error:

| Line starts with | When |
|---|---|
| `request: waiting for the user to approve ID` | A new request was saved, or the agent ran the command again for a waiting request whose runner never started |
| `request: ID had been dismissed in the Herdr popup` | You dismissed the waiting request in the popup, and the agent ran the command again. The request is back in the popup queue |
| `request: still waiting for approval of ID` | No answer within 90 seconds; exit 3 |
| `request: the phone question failed` | After `still waiting`, when the phone question ended without an answer |
| `request: the request was refused:` | The adapter refused, or the request file is not JSON; the reason follows; exit 2 |
| `request: the run of ID failed and changed nothing` | Exit 5; rerun with `--retry` before TOOL to ask again |
| `request: declined ID` | Exit 4 |
| `request: the user's comment:` | After `declined`, when the user typed a comment in the popup |
| `request: the run of ID was cut off or failed` | Exit 6 |
| `request: ID ran but its result was not saved` | The run ended, but pdev could not save its result. This command exits 0 or 5 from the run's `exit`, and reruns exit 6 |
| `request: cannot run approved ID` | Exit 1; the request stays approved, so a rerun runs it once the cause is fixed |
| `request: request ID has version` | Exit 1; a newer pdev saved it, so update pdev, then rerun |
| `request: no approval adapter is registered for "TOOL"` | Exit 1; no registry file names TOOL, and nothing is saved |
| `request: approval adapter "TOOL" is named in both` | Exit 1; the two registry files follow |
| `request: FILE: program "PATH" is not an executable absolute path` | Exit 1; registry file FILE names a `program` that is relative, missing, a folder or not executable, and nothing is saved |
| `request: FILE: tool "NAME" must be 1 to 32 lowercase letters, digits, '.', '_' or '-', starting with a letter or digit` | Exit 1; registry file FILE holds a bad tool name, which fails every tool |

## Registry

Each adapter has one JSON file in
`${XDG_CONFIG_HOME:-$HOME/.config}/pde/approval-adapters.d/`, ending in
`.json`:

```json
{"tool": "demo-tracker", "program": "/usr/local/bin/tracker", "args": ["approval"]}
```

| Field | Meaning |
|---|---|
| `tool` | The TOOL agents pass; 1 to 32 lowercase letters, digits, `.`, `_` and `-`, starting with a letter or digit |
| `program` | Absolute path of an executable program |
| `args` (optional) | Arguments put before `prepare` or `run` |

A file that is not JSON, or that holds a bad tool name, fails the
whole registry: every tool's requests exit 1, and the error names the
file. For a bad name the error is
`FILE: tool "NAME" must be 1 to 32 lowercase letters, digits, '.', '_' or '-', starting with a letter or digit`.
When two files name the same tool, `request` fails for that tool only,
and the error names both files. No tool has an adapter without a file.
[Adapter registry files](adapter-registry.md) lists every rule.

## Adapter Messages

pdev starts the program with its `args`, then `prepare` or `run`. pdev
passes the arguments as a list, never through a shell. The program runs in
the folder where the agent ran `request`. pdev writes one JSON
object to standard input and reads one from standard output. Every reply
holds `"protocol": 1`. pdev treats the program as failed when it exits
nonzero, replies after its time limit, or replies with more than 1 MiB,
text that is not JSON, JSON pdev cannot read, or a `protocol` other
than 1. To report that the change failed, the program still exits 0 and
sets the reply's `exit` field to a nonzero value.

### Prepare

Prepare gets:

```json
{"protocol": 1, "tool": "demo-tracker", "action": "create-issue", "directory": "/srv/project", "request_id": "ID", "input": {"title": "Login button does nothing"}}
```

`input` is the request file's JSON as the agent wrote it, and `directory`
is the folder `request` ran in. `request_id` is the ID the request will
be saved under, so the adapter can show it in the text you approve.
Prepare must only read. It replies with `payload` and `card`, or with
`refused`:

| Field | Meaning |
|---|---|
| `payload` | Any JSON; pdev saves it with its SHA-256 hash and gives it to run |
| `card` | What the popup, the terminal prompt and the phone show |
| `refused` | Why the agent must change the request; exit 2, and nothing is saved |

Card fields:

| Field | Meaning |
|---|---|
| `tool` | The tool's name as people read it, such as `Demo tracker`. It need not match the registry's `tool`. The notification title is `LABEL approval on HOST`, where LABEL is this name. An empty `tool` gives the title `Approval on HOST` |
| `action` | The change as people read it, such as `create issue`. It need not match ACTION |
| `target` | What it changes, such as `#12`; empty for a create |
| `where` | Project, repository or file |
| `subject` | Title or summary |
| `preview` | An object with two optional keys. `fields` holds up to 8 `[name, value]` pairs, each drawn as one line, such as `[["Labels", "bug"]]`. `text` holds free text, such as the issue body |
| `full` | The text you approve; required; `v` in the popup shows it |
| `risk` | Required; `normal`, or `high`, which puts `!` before the popup's queue position |
| `phone` | Required; `ask` sends the phone question; `notice` and `none` send nothing to the phone, so you answer in Herdr or a terminal |

Any agent can write a request file, so an adapter checks the request
itself in prepare, whichever program filed it. GitHub's adapter, for
one, builds the text it shows and the command it runs from the same
`gh` arguments. It also runs the checkout's `ci/scan` check on the
title and body.

pdev rejects a card with no `full` text, `full` over 1 MiB, more than 8
preview fields, or a `risk` or `phone` that is missing or not one of the
values above. The agent then gets exit 1.

### Run

Run gets the saved payload and the request's ID:

```json
{"protocol": 1, "tool": "demo-tracker", "action": "create-issue", "directory": "/srv/project", "request_id": "ID", "payload": {"title": "Login button does nothing"}}
```

It makes the change once and replies:

| Field | Meaning |
|---|---|
| `exit` | Required; `0` when the change worked |
| `output` | Text the agent gets on exit 0 or 5; on exit 6 it gets none. pdev keeps the first 64 KiB |
| `key`, `url` (optional) | What the change made or touched, such as `demo-31` |
| `verified` (optional) | The adapter read the change back and it matches; pdev saves it in the approval record |
| `unchanged` (optional) | With a nonzero `exit`, the tool did not change, so `--retry` may ask again |

A run that times out, fails, replies badly, or has a nonzero `exit`
without `unchanged` may already have changed the tool. pdev saves it as
interrupted, and reruns exit 6 without running it again. When the agent's
command is killed during a run, the adapter keeps going and may still
make the change. Its reply is lost, so reruns exit 6 too.

[Keep a run short](../how-to/add-an-approval-adapter.md#keep-a-run-short)
says why a run should take far less than its 10-minute limit.

## Files

Every tool's request is saved as one approval record, `ID.json`, in
`${XDG_STATE_HOME:-$HOME/.local/state}/pde/approval/`.
[Files](requests.md#files) lists that folder's lock and temporary files.
Before run, pdev checks that the saved payload still matches its
`payload_sha256`. It also checks that the registry still names the
program that prepared the request. Each run adds one line to
`${XDG_STATE_HOME:-$HOME/.local/state}/pde/approval-runs.log`. The line
holds the request ID, the tool name and the time.

## Request ID

The ID is a SHA-256 hash of the tool, the action, the request file's
exact bytes and the directory (`approval.BuildRecordID`). Two request files that differ only in
spacing are two requests. The ID is 64 characters of `0-9` and `a-f`. Every
command that takes an ID refuses another form before it reads a file,
so an ID cannot name a file outside the state folder.

## Limits

| Limit | Value |
|---|---|
| Wait for an answer | 90 seconds |
| Prepare | 15 seconds |
| Run | 10 minutes |
| Adapter reply | 1 MiB |
| Saved run output | 64 KiB |
| Card `full` text | 1 MiB |
| Card preview fields | 8 |
| A saved request expires | 4 hours after it was made, answered or run, whichever is last; a rerun then asks again |
