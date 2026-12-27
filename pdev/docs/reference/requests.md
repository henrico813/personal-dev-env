# States, Exit Codes, and Files

## Commands

| Command | Behavior |
|---|---|
| `pde-gh-write pr OPERATION [ARGS]` | Record the request, wait for an answer, run `gh` once |
| `pde-gh-write --retry pr OPERATION [ARGS]` | The same, but a request whose `gh` run failed is asked again as a new request; any other request is handled as without `--retry` |
| `pde-pr-approve REQUEST_ID` | Show a pending request in `less` and ask for `yes` or `no`. An ID that is not 64 characters of `0-9` and `a-f` is refused, here and in every mode below that takes an ID |
| `pde-pr-approve --herdr-popup` | Run by Herdr to draw the popup, starting with the request in `PDE_REQUEST_ID` |
| `pde-pr-approve --herdr-inbox` | Open the popup on the oldest pending request, dismissed or not; with none, on [other machines](#other-herdr-machines) when one is saved; or say why it cannot |
| `pde-pr-approve --moshi-ask ID` | Not for people: started by the program that files a request, such as `pde-gh-write`, to send the phone question and save the answer |
| `pde-pr-approve --herdr-notify ID` | Not for people: started by the same program to record the agent's Herdr pane and open the popup, or to clear the pane marker of an expired request |
| `pde-pr-approve --pde-runner ID` | Not for people: started by the same program, or by `pde-pr-approve` when an approval finds the runner dead, to run the request with its tool's registered adapter once it is approved |
| `pde-gh approval-adapter prepare` and `run` | Not for people: started by pdev as the [adapter program](#adapter-program-messages) of `github` |

### What pde-gh-write Accepts

`OPERATION` is one of `create`, `edit`, `comment`, `review`, `merge`, `ready`,
`close`, or `reopen`. Other operations and `--web` or `-w` are refused.
Also refused, because the program could show text other than what `gh`
posts:

- A short option joined to its value or to other options, such as
  `-bTEXT`, `-b=TEXT`, or `-db`. Give each option on its own, with a
  space before its value.
- An argument starting with `-` right after an option that
  `internal/ghtool/request.go` does not list for that operation, since
  `gh` may take it as that option's value.
- `--` and everything after it.

Refused, because the approval could not name one pull request:

- A pull request URL as the target, for every operation. `gh` takes
  the repository from the URL, even with `--repo`. Give the number and
  `--repo OWNER/REPO`.
- A command, other than `pr create`, with an option that
  `internal/ghtool/request.go` does not list before the number. Give
  the number right after the operation.
- A command with no number, or with a branch, when `gh pr view` finds
  no pull request for it. The message holds the first line of what
  `gh` said, such as that it is logged out. It keeps only the
  characters U+0020 to U+007E of that line, and cuts it at 200 of them
  with `...`. Give the number.
- An argument that is not an option after `pr create`, such as
  `pr create 12`. `gh pr create` takes options only.

`pde-gh-write` looks the number up. For a command with no number, or
with a branch, it asks `gh pr view` each time the command runs, before
it files or finds the request. It puts the number right after the
operation, so `pr merge --squash` on the branch of pull request 5 is
filed as `pr merge 5 --squash`. It prints one line that names the
number, and the card and the run use it. Its other messages then name
the command to rerun with that number in it, such as
`pde-gh-write pr merge 5 --squash`. That command needs no lookup, so it
reads the result of this request whichever branch is checked out. The
number is part of the [request ID](#request-id):

- The same command on another branch is another request, with its own
  card and its own answer.
- The same command on the same branch finds its request, as long as
  `gh` answers the lookup.
- When `gh` does not answer, the rerun is refused. The command typed
  with the number right after the operation finds the same request
  without a lookup.

A command filed with `request github ACTION FILE` gets no lookup. A
file whose command, other than `pr create`, names no number is refused.

The first line of the card lists every option of the command after the
number, such as `comment #12 --delete-last --yes`. It leaves out the
repository, the title and the body, which have their own lines. A title
or body that the command sets to nothing shows there as `empty title`
or `empty body`. The phone question shows that line whole. The popup's
header shares its row with the queue position. At 37 columns it shows
at least 28 characters of the line, and at 40 columns with `1 of 1` it
shows 33. For a first line longer than 28 characters, the rows below
the title list every option again, and `empty title` or `empty body`
when the command has one. The first of these rows starts with
`options:`.

Refused, because the popup's first screen could not show every option:

- A command whose options take more than 102 characters, which is three
  full rows of the popup. A value longer than a row goes on in the next
  row. Leave out options that repeat a default, or use several commands.

Refused before anyone is asked, when the checkout has a `ci/scan`
script: a title or body that `ci/scan text` finds private text in, or
cannot check. The message shows the scan's rule and line, where line 1
is the title, and never the text.

Refused to keep a stack of PRs in order, one approval per PR:

- `pr create --base BRANCH` when `BRANCH` is not the default branch
  and has no open PR. Open that branch's PR first.
- `pr merge` of a PR in a GitHub stack while open PRs sit below it,
  since GitHub would merge them too. Merge the lowest one first.
- `pr merge` of a PR in a GitHub stack without `--squash`, `--merge`,
  or `--rebase`, or with an option GitHub's merge API for stacks lacks,
  such as `--auto` or `--delete-branch`.

A PR in a GitHub stack merges through that API instead of `gh pr merge`,
which GitHub refuses for it; `pde-gh-write` waits up to 25 seconds for
the result. When a merge without `--auto` fails, it reads the PR again
and counts the merge as done if GitHub shows it merged. After a merge
succeeds without `--auto`, it moves the open PRs based on the merged
branch to the merged PR's base, except PRs in a GitHub stack, which
GitHub moves itself. It then runs `card merged` with the PR's URL, so
the kanban cards linked to the PR update, and shows card's output. If
`card` is missing, fails, or runs over 20 seconds, it prints one warning
and still exits 0. If it cannot look up the PR, it runs `gh pr merge` as
given, moves nothing and skips `card`.

## States

| State | Set by | Meaning |
|---|---|---|
| `pending` | The program that files the request, such as `pde-gh-write` | Waiting for an answer |
| `approved` | An answer | Approved in a terminal, popup, or phone; the run has not started |
| `declined` | An answer | Declined in a terminal, popup, or phone |
| `running` | Filing program or runner | The run started; if found later, that run died |
| `ran` | Filing program or runner | The run succeeded, or failed and changed nothing; `exit_code` and `output` hold the result |
| `interrupted` | Filing program or runner | The run ended without pdev knowing whether the tool changed, such as an adapter program that timed out; it never runs again |

## pde-gh-write Exit Codes

| Code | Meaning |
|---|---|
| `0` | `gh` succeeded, now or in an earlier run, or a merge call failed but GitHub then showed the PR merged |
| `1` | This program failed, such as no real `gh` or an unreadable record, or GitHub failed or had not finished a stack merge |
| `2` | The command or its arguments were refused |
| `3` | No answer within 90 seconds; the runner runs `gh` once approved, so rerun only to read the result |
| `4` | The request was declined |
| `6` | An earlier run was interrupted; it is never retried |
| other | Passed through from `gh` |

`gh`'s own exit codes pass through too, and `gh` also uses 1, 2, and 4. Lines
on standard error that start with `pde-gh-write:` come from this program.
What `gh` prints, on standard output and standard error alike, is saved and
then printed on standard output after `gh` exits, so a rerun can print it
again.

Status lines on standard error:

| Line starts with | When |
|---|---|
| `pde-gh-write: waiting for approval` | A new request was saved; the line holds its ID |
| `pde-gh-write: ID had been dismissed in the Herdr popup; it is back in the popup queue` | A rerun of a waiting request dismissed in the popup; the popup opens it again |
| `pde-gh-write: still waiting for approval of ID` | No answer within 90 seconds; exit 3 |
| `pde-gh-write: the phone question failed` | After `still waiting`, when `moshi_error` is set; the line holds the reason |
| `pde-gh-write: already ran ID, exit N` | A rerun of a request that ran; the saved `gh` output follows |
| `pde-gh-write: to ask for approval again` | After `already ran` when `N` is not 0; rerun with `--retry` before `pr` to ask again |
| `pde-gh-write: declined ID` | A rerun of a declined request; exit 4 |
| `pde-gh-write: interrupted ID` | A rerun of an interrupted request; exit 6 |

## pde-pr-approve Exit Codes

| Code | Meaning |
|---|---|
| `0` | Answer recorded; another answer arrived or the request expired while `less` was open; or input closed with no answer |
| `1` | No pending, unexpired request with that ID; no terminal; `less` failed; or the answer could not be read or saved |
| `2` | Missing or extra arguments |

## The Guard

The guard is the `gh` mode of `pde-gh`. The installer links
`~/.local/bin/gh`, `~/.local/bin/pde-gh-guard` and
`~/.local/bin/pde-gh-write` to `pde-gh` in the full profile only, and the
program picks the guard by the name it was started under.
With `PDE_GH_WRITE=1` it runs the real `gh` with any arguments.
Otherwise it refuses:

- `gh pr create`, `new`, `edit`, `comment`, `review`, `merge`, `ready`,
  `close`, and `reopen`.
- `gh api` with a path that contains `pulls`, or `issues/` followed by
  `comments`, when the method is `POST`, `PATCH`, `PUT`, or `DELETE`, or
  when `-f`, `-F`, `--field`, `--raw-field`, or `--input` is given.
- `gh api graphql` when any argument contains `mutation`.

`pde-gh-write` accepts each refused `gh pr` command except `new`; use
`create` instead. It accepts no `gh api` command.

The real `gh` is the first executable `gh` on `PATH` that is not this
program. `chezmoi/dot_zshrc.tmpl` puts `~/.local/bin` before aqua's folder
so the guard is found first. When that `gh` is aqua's shim, the guard runs
the newest `gh` aqua installed instead. Without its config, such as in a
systemd unit, the shim would run the first `gh` on `PATH`, the guard again.

The guard runs the real `gh` as a child with `PDE_GH_GUARD_PID` set to its
own pid. A guard started by that child stops with exit code `1`, so a loop
through a shim fails at once instead of spinning.

| Code | Meaning |
|---|---|
| `1` | No real `gh` on `PATH`, which prints `gh guard cannot find the real gh executable`, or the guard was started by its own `gh` |
| `2` | Refused; prints the message below for the command |
| other | Passed through from the real `gh` |

| Refused command | Message |
|---|---|
| `gh pr` writes except `new` | `Use pde-gh-write for pull-request writes; it asks the user for approval.` |
| `gh pr new` | `Use pde-gh-write pr create instead of gh pr new; it asks the user for approval.` |
| `gh api` writes | `gh api cannot change pull requests or comments here; use the matching pde-gh-write pr command, such as pr comment, or ask the user.` |

## Herdr Popup

| Input | Effect |
|---|---|
| First tap on `APPROVE` or `DECLINE` | Select it; shows `tap APPROVE again to confirm` or `tap DECLINE again to confirm` |
| Second tap on the selected button | Approve or decline |
| Tap elsewhere, or type | Clear the selection |
| `yes` or `no`, then Enter | Approve or decline; any case; anything else asks again |
| Backspace or Delete | Remove the last typed character |
| `v` | Show the full request in `less`; leftover keys are discarded after it closes |
| `g` | Close the popup and focus the requesting agent's pane |
| `q` | Dismiss: the request stays pending but no longer opens on its own |
| Esc or an arrow key | Nothing; Esc interrupts the agent and Up recalls its history, so neither dismisses |

Only the press of a left-button tap counts. Input typed before the screen
draws is discarded, and taps and Enter are ignored for 600 ms after each
request appears, while the popup shows `one moment...`. The popup
redraws when its size changes. The first line shows the queue position, such
as `1 of 2`; after an answer or dismissal the popup moves to the oldest
request still waiting. It moves on the same way, saving nothing, once the
request it shows is answered on the phone or in a terminal, or expires. It
checks each second, except while `v` shows the full text.

The popup is 40x16 in
`chezmoi/dot_local/share/pde/herdr-plugins/pde-approval/herdr-plugin.toml.tmpl`,
leaving 37x14 inside the border. Buttons are three rows tall from 16
rows, two rows from 11
to 15, and one row below 11; below 7 rows only the first line is drawn.
Typed keys and notices share the line after the request text; when both
do not fit, only the notice is shown.

`pde-pr-approve --herdr-popup` exits 1 when `PDE_REQUEST_ID` is empty or that
request is not pending, and 1 if saving an answer fails. It exits 0 when the
queue is empty, when closed without an answer, or after `g`. With
`PDE_CHECK_MACHINES=1` and no `PDE_REQUEST_ID`, it shows the other machines
instead and exits 0 when closed.

`pde-pr-approve --herdr-inbox` exits 0 after opening the popup or showing a
`No approvals waiting` notification, which it shows only when no enabled
Herdr machine is saved. It exits 1 when the popup cannot be
opened, after a notification that says why; see
[When Herdr refuses the popup](#when-herdr-refuses-the-popup). It also
writes `pde-pr-approve: cannot open the approval popup: REASON` to
standard error, and a line for each `herdr` command that failed, such as
the notification. `herdr plugin log list` shows them.

While it runs, `pde-pr-approve --herdr-popup` saves its process ID and
the workspace ID from `HERDR_PLUGIN_CONTEXT_JSON` in the `open-popup` file and removes it on exit.

### Context Lines

The popup starts with these lines, and the phone question asks the first
one as a question. A line whose value is unknown is left out.

| Line | Holds | Source |
|---|---|---|
| 1 | What is asked and of what, such as `comment #12`. A card with a `tool` label starts with it, as in `Tracker: comment #12` | The card's `tool`, `action` and `target` |
| 2 | Where, such as a repository or a project | The card's `where` |
| 3 | The Herdr workspace and agent title, such as `app / review login fix`; the OpenCode session ID when Herdr does not know the agent | `herdr agent list`, found by `OPENCODE_SESSION_ID`, then `herdr workspace list` |
| 4 | The subject, such as a title | The card's `subject` |

The tool's adapter program fills the card once, when the request is
made, and the Herdr lookups run once then too. Without
`OPENCODE_SESSION_ID`, line 3 is left out and Herdr is not asked.

GitHub's adapter fills its card like this:

| Line | Holds | Source |
|---|---|---|
| 1 | `comment #12`, `merge #185`, or `create PR`, then the command's options, as in `merge #185 --squash` | The command as it was filed, which always holds the number |
| 2 | The repository, or `dir: ` and the folder name when `gh` finds none | `--repo`, otherwise `gh repo view` |
| 4 | The new title when the request sets one, otherwise the PR's current title | The command, otherwise `gh pr view` |

For `pr edit`, its approval text also shows the PR's current title and
body next to the requested ones.

### Opening the Popup

When `HERDR_ENV` is `1`, the program that files a request, such as
`pde-gh-write`, starts `pde-pr-approve --herdr-notify ID` for a new
request, which saves the
agent's pane, workspace and title, then does these steps. Their errors do not stop the request; a popup that
does not open changes the notification in step 3:

1. It sets the `Approval waiting` marker on the agent's pane.
2. It runs `herdr status server` to find Herdr's socket and sends one
   request there: open the `approval` pane of the `pde.approval` plugin as
   a popup with the keyboard on it, with the request ID in
   `PDE_REQUEST_ID`. The plugin file tells Herdr the popup's size and to
   run `pde-pr-approve --herdr-popup` in it.
3. It shows a Herdr notification with a sound, titled
   `TOOL approval on HOST`, where `TOOL` is the tool name the request's
   card shows and `HOST` is this computer's hostname. A card with no tool
   name, such as a pull request write's, is titled `Approval on HOST`.
   When the popup opened, the body is `Answer the popup in NAME`, where
   `NAME` is the label of the workspace Herdr has focused, which is where
   it draws the popup; `Approval is waiting` when Herdr does not say.
   Otherwise the body says why the popup did not open.

If the request is answered before step 2, the marker is removed and no
popup opens.

### When Herdr Refuses the Popup

Herdr opens one popup at a time and answers `ui_busy` while a popup,
Settings, or Copy mode is open. The notification body then says:

| Body | When |
|---|---|
| `Approval waiting: answer the popup in NAME` | `ui_busy`, and `open-popup` names a running approval popup; `NAME` is its workspace label |
| `POPUP is open in NAME. Close it, then press Ctrl+b a` | `ui_busy`, and `open-popup` names a running popup of another PDE tool; `POPUP` is its `name`, such as `Comment review` |
| `Close the open Herdr popup or menu, then press Ctrl+b a` | `ui_busy` without a running popup in `open-popup` |
| `Cannot open the approval popup: REASON` | Any other failure, such as no Herdr socket |

For a new request the body replaces `Answer the popup in NAME`. The inbox
shows it too, and for the first two bodies it first runs
`herdr workspace focus` on that workspace. A new request never moves
the screen.

## Queue, Inbox, and Marker

- The queue is every waiting request that is not dismissed, oldest first
  by creation time. One popup works through it; whichever popup you
  answer in moves on through the same queue.
- `q` dismisses a request: it keeps waiting and can still be
  answered on the phone or in a terminal, but the queue skips it
  until the agent reruns the command, which opens the popup again.
- The inbox, `pde-pr-approve --herdr-inbox`, runs from `prefix+a`
  (Ctrl+b, then a) in Herdr. It opens the popup on the oldest waiting
  request, dismissed or not, then continues through the queue. It
  lists only the requests of the machine selected in Herdr.
- While a request waits, Herdr's sidebar shows `Approval waiting` on the
  pane of the agent that asked. The pane is found by matching
  `OPENCODE_SESSION_ID` in `herdr agent list`. Herdr does not list a
  subagent's session, and on some computers no OpenCode session at all;
  such a request has no marker, and `g` only closes the popup.
- The marker also sets the pane token `pde-approval`, which other
  machines read. The token stays until no waiting request from that
  pane is left, dismissed or not, because the inbox lists dismissed
  requests too. Herdr keeps neither the title nor the token when it
  restores a session after a restart, so a request still waiting then
  shows as `none waiting` on other machines until a new request from
  that pane marks it again. A request without a marker sets no token,
  so other machines do not count it.
- The `Approval waiting` title belongs to the pane, so it stays until
  no waiting, undismissed request from that pane is left. It is set with
  a four-hour time limit.

## Other Herdr Machines

With nothing waiting here and an enabled machine in
`herdr machine list --json`, the inbox opens the popup with
`PDE_CHECK_MACHINES=1` and no request. The popup shows
`Checking other machines...` and runs, for each enabled machine at
once, `herdr --machine ID pane list` and `herdr --machine ID workspace
list`. It then shows:

| Line | When |
|---|---|
| `NAME: N waiting in`, then one workspace label per line | `N` panes carry the `pde-approval` token; one agent can hold several requests |
| `NAME: none waiting` | No pane carries the token |
| `NAME: not reachable` | `herdr --machine` failed or took over 20 seconds |
| `NAME: cannot read its panes` | `pane list` printed something that is not Herdr's JSON |
| `No other machines found.` | The popup's own `herdr machine list` found no enabled machine |

`q`, Esc, Enter, or a tap closes it. The check only reads; answer a
request on its own machine. The count is a hint: any program on that
machine can set the token or rename a workspace, but none of that can
approve a request. The screen shows that machine's workspace labels on
every client that opens it, a phone included.

## Phone Question

`pde-pr-approve --moshi-ask` runs:

```bash
moshi-hook ask --require-remote --source TOOL --timeout 4h QUESTION
```

`TOOL` is the request's registry name, such as `github`. When the
request's card shows a tool name, `--label NAME` follows `--source TOOL`,
so the phone shows that name.

`moshi-hook` refuses some names. pdev checks only the first rule below,
when it reads the registry files, and a file whose tool name breaks it
fails every lookup; see
[Adapter registry files](adapter-registry.md#rules). A tool whose names
break another rule gets no phone question; the popup and the terminal
still work. A refused name is no decline: `moshi-hook
ask` exits 2 on such a usage error, and pdev reads only exit 0 as yes
and exit 1 as no. The request keeps waiting, and the refusal is saved
in `moshi_error`. The rules:

- `TOOL` must be 1 to 32 lowercase letters, digits, `.`, `_` or `-`,
  and start with a letter or digit.
- `TOOL` and `NAME` must not be the name of an agent `moshi-hook` has
  built in, and `TOOL` must not be a name it keeps for its own
  commands.
- `NAME` must not be longer than the label limit of `moshi-hook`,
  which its refusal prints.

`QUESTION` is `Approve` and the first context line, followed by the other
context lines, built from the saved record. pdev sends Moshi only
`TOOL`, `NAME` and these lines. The card's preview, its full text and
the payload stay on this computer.
`--require-remote` means only the phone can answer: `moshi-hook` never
asks in the terminal instead.

When `HERDR_ENV` is `1`, `--moshi-ask` first waits until the request is
30 seconds old, then reloads the record and runs `moshi-hook` only if the
request is still pending. Otherwise it runs `moshi-hook` at once.

| moshi-hook exit | Result |
|---|---|
| `0` | Approve, if the request is still pending |
| `1` | Decline, if the request is still pending |
| other, or not started | No answer; the exit status and the last line `moshi-hook` printed are saved in `moshi_error` |

`--moshi-ask` itself exits 1 for wrong arguments or when the record cannot be
locked or saved, and 0 otherwise. An answer from the terminal or popup, or
the runner when the request expires, ends a running phone question with
`SIGTERM` to its process group. `moshi-hook` has no way to withdraw a
question it already sent, so that card stays on the phone and shows
"timed out" when its four hours end.

## Runner

The runner is `pde-pr-approve --pde-runner ID`, the same for every tool.
It checks the record once a second until the request is answered or
expires. It then looks the record's `tool` up in the
[registry](adapter-registry.md) and runs the request with that program.
The runner's exit code is not read by anything.

When the request expires, the runner ends the phone question and clears
the sidebar marker before it exits.

## Adapter Program Messages

pdev starts a tool's registered program with `prepare` or `run` as the
last argument, in the directory of the request. It sends one JSON object
on standard input and reads one from standard output. Every message and
reply holds `"protocol": 1`.

| Verb | pdev sends | The program replies |
|---|---|---|
| `prepare` | `tool`, `action`, `directory`, `request_id` and `input`, the request as the agent's command filed it | `payload` and `card`, or `refused` with the reason the agent must fix |
| `run` | `tool`, `action`, `directory`, `request_id` and `payload`, as approved | `exit`, and optionally `output`, `key`, `url`, `verified` and `unchanged` |

`request_id` is the ID the record is saved under, so a program can show
it in the text the user approves. `prepare` must not change the tool and
has 15 seconds; `run` has 10 minutes. A program that exits nonzero, runs
out of time, or replies with more than 1 MiB or with text that is not
this JSON is an error: a `prepare` then saves nothing, and a `run` is
saved as `interrupted`.

`pde-gh approval-adapter` is this program for `github`. Its `run`
replies with a nonzero `exit`, `unchanged` and the reason in `output`,
and runs nothing, when it finds no `gh`, when the payload is not a
`gh pr` command, or when `action` is not the payload's `gh` subcommand.

## Files

Every request is saved as an approval record in the state directory,
`${XDG_STATE_HOME:-~/.local/state}/pde/approval/`. It is created with mode
0700 and the files with 0600.

| File | Purpose |
|---|---|
| `ID.json` | The approval record, one JSON object in the format every tool uses |
| `ID.json.lock` | Lock file; only the program holding it may change the record or run the request |
| `.record-*` | Temporary file while a record is saved |
| `open-popup` | JSON with `pid`, `workspace_id`, and for another tool's popup `name`, of the open PDE popup; removed when it closes. See [Another Tool's Popup](#another-tools-popup) |

Each run of an approved request adds one line to
`${XDG_STATE_HOME:-~/.local/state}/pde/approval-runs.log`: the request ID,
the tool name and the time in UTC, such as
`3f9c... github 2026-12-20T18:04:11Z`. A rerun that prints a saved result
adds no line. A request ID on two lines ran again, as after expiry or a
retry, such as `pde-gh-write --retry`. No program trims the log.

The fields of a record, with those omitted when empty marked as
optional. Every tool's record has them:

| Field | Meaning |
|---|---|
| `version` | The file format's version, `1`. A file with a higher version came from a newer pdev, and one with none from an older pdev; neither is answered or run |
| `id` | Request ID |
| `tool` | The tool the request changes, such as `github` for a pull request write |
| `action` | The request's subcommand, such as `merge` |
| `adapter` | The registry's program for the tool when the request was made, such as the path of `pde-gh` for `github`. The request never runs once the registry names another |
| `payload` | The change the user approves, as the tool's adapter prepared it |
| `payload_sha256` | SHA-256 of `payload`. A request whose payload no longer matches it never runs |
| `card` | What the popup, the phone question and the notification draw. `card.full` is what `less` shows the approver |
| `directory` (optional) | Where the request was made; the run starts there |
| `created` | Creation time; orders the queue |
| `updated` | Last save; expiry counts from it |
| `state` | See [states](#states) |
| `exit_code` | The exit code of the run |
| `output` (optional) | Up to 64 KiB of the run's output |
| `key`, `url` (optional) | What the run made or touched, when the adapter reports it |
| `verified` (optional) | The adapter read the change back and it matches |
| `unchanged` (optional) | A failed run changed nothing, so the request may be asked again, as `pde-gh-write --retry` does. GitHub's adapter sets it for every run |
| `moshi_pid`, `runner_pid` (optional) | Process IDs of the running phone question and runner |
| `dismissed` (optional) | Dismissed from the popup |
| `moshi_error` (optional) | Why the last phone question ended without an answer; cleared when a new one starts |
| `session_id` (optional) | OpenCode session that asked |
| `session_title`, `workspace` (optional) | Herdr agent title and workspace label |
| `pane_id` (optional) | Herdr pane of the agent that asked |

The `payload` of a `github` record holds the approved `gh pr` command:

| Field | Meaning |
|---|---|
| `args` | Arguments given to `gh`, with a body file changed to `--body-file -` and the PR number in place of a branch or of none |
| `title`, `body` | Requested title and body; `body` holds body-file contents |
| `body_file` | `body` is sent to `gh` on standard input |
| `approval_text` | The text the approver reads, also saved as `card.full` |
| `gh` (optional) | The real `gh` found at creation; a run uses it when its own `PATH` holds no `gh` |
| `repo` (optional) | `--repo` value, or the repository `gh` found. The run names it to `gh` in `GH_REPO` |
| `pr_title` (optional) | Current PR title, when the request sets none |

### Another Tool's Popup

A PDE tool with a Herdr popup, such as comment review, should save
the same file while its popup runs, so a refused approval can name
it. It should write one JSON object, in any language:

```json
{"pid":4242,"workspace_id":"w1G","name":"Comment review"}
```

`pid` is the popup's own process ID. `workspace_id` is
`workspace_id` from `HERDR_PLUGIN_CONTEXT_JSON`. `name` is what the
user calls the popup; keep it under 20 characters. The tool should
remove the file when its popup exits. A file whose `pid` is not running is
ignored, so a killed popup does no harm. Files without `name` are
approval popups.

## Environment

| Variable | Use |
|---|---|
| `XDG_STATE_HOME` | Root of the state directory; `~/.local/state` when unset |
| `PATH` | Only full-path folders count, so an empty entry or `.` never picks a `gh` in the working directory. The `gh` run is the first executable one that is not this program, so with [the guard](#the-guard) linked as `gh` it is the real `gh`, or the newest aqua `gh` in place of aqua's shim. `herdr` and `card` are each the first on `PATH`, otherwise the one in this program's folder: Herdr runs the inbox and popup with its server's `PATH`, which may lack `~/.local/bin`, where the installer puts them. A `card` from this program's folder runs with that folder first on its `PATH`, so it finds the programs it runs there |
| `PDE_GH_WRITE` | Set to `1` for the approved `gh` only, so the guard lets it through |
| `HERDR_ENV` | Herdr sets it to `1` in its terminals; then a new request opens the Herdr popup, shows a notification, sets the sidebar marker, looks up the Herdr agent, and makes the phone question wait until the request is 30 seconds old |
| `PDE_REQUEST_ID` | Set by Herdr for `--herdr-popup`: the request to show first |
| `PDE_CHECK_MACHINES` | Set to `1` by the inbox for `--herdr-popup` when nothing waits here: show [other machines](#other-herdr-machines) |
| `HERDR_PLUGIN_CONTEXT_JSON` | Set by Herdr for `--herdr-popup`: JSON whose `workspace_id` is the workspace the popup opened in; saved in `open-popup`. Herdr does not set `HERDR_WORKSPACE_ID` there |
| `OPENCODE_SESSION_ID` | The OpenCode session running the agent, which OpenCode sets for every shell command an agent runs; recorded as `session_id` and used to find the agent's pane |

## Request ID

The ID is the SHA-256 of the JSON array
`[tool, action, request, directory]`, the same for every tool:

- `tool` is the tool's name in the [registry](adapter-registry.md),
  `github` for `pde-gh-write`.
- `action` is the request's action. For `pde-gh-write` it is the
  `OPERATION`, such as `merge`.
- `request` is the bytes the filing program hands the adapter's
  `prepare`, which JSON encodes as base64. `pde-gh-write` sends two
  fields as JSON, the `filedCommand` in `internal/ghtool/adapter.go`.
- `directory` is the folder the request was made in. For `pde-gh-write`
  it is the working directory.

The two fields are:

- `args`, the arguments given to `gh`, with each body file changed to
  `--body-file -`. `pde-gh-write` puts the pull request's number in
  them when the command gave a branch or none.
- `body`, the contents of the `--body-file` or `-F` file, which `gh`
  reads on standard input. It is empty without a body file.

GitHub's adapter reads only these two fields, whichever program filed
them. Its `prepare` builds the approval text, the card and the saved
command from them:

- The command line shown is `gh` followed by each argument in `args`,
  quoted, so a body file shows as `-`.
- The title is the value of `--title`, `-t`, or `--subject`.
- The body is the value of `--body` or `-b`, or `body` for a body
  file. For `pr close` and `pr reopen`, it is the value of `--comment`
  or `-c`.

`prepare` refuses a command that `pde-gh-write` does not
[accept](#what-pde-gh-write-accepts), a body file given as a path, and
an `action` that is not the `gh pr` subcommand in `args`. It refuses a
command, other than `pr create`, whose `args` name no pull request
number, since it never looks one up. It also runs the `ci/scan` check
on the title and body.

The adapter is not asked for the ID. The values it looks up, such as
the repository name and the PR title, are never part of it. The PR
number that `pde-gh-write` looks up is part of it, inside `args`, so a
command on two pull requests makes two requests. A `pr create` names no
number and no branch. The same `pr create` with the same text, filed
from one folder on two branches, is one request, and it runs once, for
the branch checked out when it runs. `--retry`, an
option of `pde-gh-write`, is left out too, so a rerun without it finds
the same request.

## PR Number

The PR number or branch is the first argument that is not an option or an
option's value. In `gh pr edit --base main 12`, that is `12`. `pr create`
has no PR number. When an option the program does not know comes before
the number, the command is refused, since that option may take the
number as its value. `pde-gh-write` replaces a branch, or no target at
all, by the number of that branch's PR before it files the command. A
URL is refused.

## Limits

| Limit | Value |
|---|---|
| Wait of `pde-gh-write` for an answer | 90 seconds |
| Wait before asking the phone, when `HERDR_ENV` is `1` | Until the request is 30 seconds old |
| Record expiry | 4 hours after the last change; saving `moshi_pid`, `moshi_error`, `runner_pid`, or `dismissed` alone is not a change |
| Each Herdr lookup while creating a request | 3 seconds |
| The `gh pr view` lookup of the number by `pde-gh-write`, each time a command without one runs | 3 seconds |
| Each `gh repo view` and `gh pr view` lookup by GitHub's adapter while creating a request | 3 seconds |
| Each stack lookup by GitHub's adapter | 10 seconds |
| Each other-machine check by the inbox popup | 20 seconds |
| Runner check interval | 1 second |
| Popup check that its request still waits | 1 second |
| Saved output of a run | 64 KiB |
| Settle pause after each popup request appears | 600 milliseconds |
