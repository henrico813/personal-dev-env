# How a Request Runs gh Once

This page follows a request of one tool, GitHub, from the agent's
command to the run. The lock, the runner, the phone question and expiry
work the same for every registered tool.

Coding agents post to your pull requests: they open them, comment, change
titles, and merge. A duplicate or unwanted post is visible to everyone and
has to be cleaned up by hand. Agents also rerun a command to find out what
happened to it. This program makes each post wait for your approval and
happen only once, however often the agent reruns the command.

`gh` is GitHub's command-line tool. The guard, a mode of `pde-gh` linked as
`~/.local/bin/gh`, stops agents from using it to write to a pull request,
so they run `pde-gh-write` with the same arguments instead; see
[the guard](../reference/requests.md#the-guard).

This check runs on your computer, not as a permission rule in the tool
that runs the agent, such as OpenCode or Claude Code. Each tool has its
own rules, and people often set them to allow every command. The check
catches careless mistakes; an agent set on getting around it can find
another copy of `gh`.

One request goes like this:

1. An agent runs a pull-request write, such as `gh pr comment 12`. Your
   `.zshrc` puts `~/.local/bin` ahead of aqua's folder on `PATH`, so the
   `gh` it finds is the guard.
2. The guard refuses the write, exits 2, and tells the agent to use
   `pde-gh-write`. Any other command passes through to the real `gh`.
3. The agent runs the same command through `pde-gh-write`, another name
   for `pde-gh`. It has the program the registry names for `github`,
   which the installer sets to `pde-gh` itself, prepare what you will
   approve. It saves that in a file and starts the runner,
   `pde-pr-approve --pde-runner`, which waits in the background.
4. If the agent runs inside Herdr, `pde-gh-write` starts
   `pde-pr-approve --herdr-notify`, which asks Herdr, through Herdr's
   socket, to open the approval plugin's popup. The popup runs
   `pde-pr-approve --herdr-popup`.
5. It also starts `pde-pr-approve --moshi-ask`, which runs `moshi-hook ask`
   to put the question on your phone. Inside Herdr, it first waits until
   the request is 30 seconds old, and asks only if you have not answered.
6. You answer in the popup, on the phone, or with `pde-pr-approve ID` in
   a terminal. The first answer counts.
7. After an approval, the agent's waiting command or the runner, whichever
   gets there first, starts the registered program once, and it runs the
   real `gh`. After 90 seconds
   the agent's command stops waiting, and only the runner is left. A
   merge may also run GitHub's merge API for stacks, move the PRs based
   on the merged branch and run `card merged`, all under the same
   approval.
8. A rerun of the same command prints the saved result instead of posting
   again.

## How It Gets Installed

`pde-installer install full` puts the pieces in place in two ways. It builds
two Go programs from `pdev/` into `~/.local/bin`. `pde-gh` is the gh tool,
linked as `gh`, `pde-gh-guard` and `pde-gh-write`; it picks its mode from
the name it was started under. `pde-pr-approve` is where you answer, and it
talks to Herdr and the phone. `pde-gh` starts it from its own folder.
It also installs `moshi-hook`. chezmoi, which
the installer also runs, places the files that tie the program into your tools:
the Herdr plugin, the `prefix+a` inbox key, and
`~/.config/pde/approval-adapters.d/github.json`, the
[registry file](../reference/adapter-registry.md) that names `pde-gh` as
the program that changes GitHub. Without that file `pde-gh-write` files
no request.
Herdr loads plugins only into a running server, so a separate script links the
plugin after each install and, when Herdr is not running, prints how to link it
later. The terminal and client profiles install none of this, and remove the
guard, `pde-gh`, `pde-gh-write`, and `pde-pr-approve` if a full install
left them. Client
keeps the `prefix+a` key in its Herdr config, which runs the inbox of the
machine Herdr shows. [Set up approval](../how-to/set-up-approval.md) lists the
steps.

The sections below explain why each step works the way it does.

## Why One Record per Request

The ID is built from the command, the title, the body, and the directory
the command runs in. The same command with the same text from the same
directory finds the same record. That is how a rerun learns the earlier
result. Changing any of these makes a new request that needs its own
answer, so an approval never covers text you did not see or carries over
to another copy of the repository.

The repository name and the PR title shown to you are looked up on GitHub
after the ID is built, so they are not part of it. If one of those
lookups fails on a rerun, the rerun still finds the same request.

The PR number is part of the ID. For a command that names none,
`pde-gh-write` asks `gh` for the number first and files the command with
it. So `pr merge --squash` on two branches makes two requests, each with
its own card and its own answer. With the number left out of the ID,
the second branch would find the first branch's request, whose card
names the first pull request. The price is one lookup on each rerun of
a command with no number. When that lookup fails, the rerun is refused
with `gh`'s reason, and the same command with the number typed after
the operation finds the request. The messages of `pde-gh-write` name
that command as the one to rerun, because the command with no number
files another request once another branch is checked out.

## Why a Request Runs Only Once

Only one program at a time can work on a request; the others wait their
turn. This is called holding the request's lock. Saving a request,
recording your answer, and running the request all happen while holding
it. If an agent runs an approved command twice at once, the second run
waits and then finds that the request already ran. The runner follows
the same rule. So the tool's adapter program runs the request once,
whether the runner or a rerun gets there first. For GitHub, that
program runs `gh`.

Before starting the adapter program, pdev marks the record as running. A
record found still marked running means that run died partway. It is
reported as interrupted and never run again, because the tool may
already have changed.

## Why the Agent's Command Waits Only 90 Seconds

The tools that run agent commands, such as OpenCode, stop a command after
about two minutes, so the wait has to end first. You often answer on the
phone much later. Without something left waiting, an approval given after
the 90 seconds would post nothing until the agent happened to rerun the
command.

## The Runner

The runner is `pde-pr-approve --pde-runner ID`, started with the request.
It is the same program for every tool. It is started apart from the agent's
command, so it keeps running when the agent's tool stops that command. It
checks the record until the request is answered or expires. When the
request is approved, it looks the record's tool up in the registry and
starts that program the same way the waiting command would, holding the
lock, in the directory where the request was made. For `github` that
program is `pde-gh`, which runs `gh`. The runner saves what the program
reports as the run's output in the record, so the agent's next rerun can
print it.

### Which gh the Runner Uses

The runner may be started again later from the popup, a terminal, or the
phone question. Their `PATH`, the list of folders searched for programs,
may not include `gh`. So the record keeps the path of the real `gh` found
when the request was made. `pde-gh` runs the `gh` on its `PATH`, and the
saved one when there is none. If neither exists, for example after `gh`
was upgraded, nothing runs and the request is saved as a failed run that
changed nothing. The agent's rerun prints why, and a rerun with `--retry`
asks you again.

### Replacing a Runner That Died

A reboot or a crash can end the runner. A rerun of a waiting request, or an
approval, checks the runner's process ID in the record and starts a new
runner if the old one is gone. Without this, a late approval would wait
until the agent reran the command.

## Why the Phone Question Is Its Own Program

When the agent's command ends, the tool that ran it stops every program the
command started. You may answer the phone hours later, so `pde-gh-write`
starts the phone question as a separate program that the agent's tool does
not stop, and does not wait for it. That program is
`pde-pr-approve --moshi-ask`. It runs `moshi-hook` for up to four hours, the
same as the request's lifetime.

When you answer on the phone, it saves your answer if the request is still
waiting. It never runs the request; the runner, the agent's waiting
command, or its next rerun does that. An answer in the popup or a
terminal, or the request expiring, ends the phone question. A question
`moshi-hook` has already sent stays on your phone, though; the next
section explains why and how the program avoids sending one.

### Why the Phone Waits 30 Seconds

`moshi-hook` cannot take back a question once it is on the phone. A
question left there after you answered in the popup shows "timed out"
when its four hours run out, and answering it changes nothing. When the
phone was asked at the same time as the popup, every request you
approved in the popup left such a card.

Most requests are answered within seconds: across 158 saved requests,
the median time from creation to the last change was about 7 seconds,
and about 80% came within 30 seconds. So when the command that started
the phone question ran inside Herdr, the phone question waits until the
request is 30 seconds old, then asks only if the request is still
waiting. An answer during the wait ends the phone question before
anything is sent. A rerun inside Herdr of a request first made outside
Herdr waits too, though a rerun opens no popup unless the request was
dismissed.

The phone is asked without waiting when no popup shows, because the
agent runs outside Herdr, and when a rerun replaces a phone question of
a request older than 30 seconds. Inside Herdr it waits even when the
popup fails to open: the popup opens in the background while the phone
question starts. The notification then says why: when another popup is
open, how to reach it; otherwise "Cannot open the approval popup" and the
reason. When herdr itself cannot be reached, no notification arrives.
A card can still be left on the phone when you answer in the popup or a
terminal after the question was sent.

The agent's command waits 90 seconds, so a phone question that fails
within a minute of asking, such as when `moshi-hook` is not paired, is
still reported to the agent before that wait ends. A later failure is
reported by the agent's next rerun.

### Why a Rerun Does Not Send a Second Question

Agents rerun a command to find out what happened to it. The request's
record keeps the process ID of the phone question, the number the system
gives a running program. A rerun of a waiting request checks whether that
program is still running:

- If it is, the rerun sends nothing, so the phone never shows two questions
  for one request.
- If it ended without an answer, for example because `moshi-hook` is
  missing, the rerun sends a new question. Otherwise you could not answer on
  the phone at all.

When the phone question ends, it removes its process ID from the record.
The system reuses process IDs, so an old one could later belong to an
unrelated program. That program would look like a running question and stop
reruns from sending a new one.

A question that ends without an answer also saves why, such as
`moshi-hook` not being paired. It runs apart from the agent's command, and
nothing reads its output, so the record is the only place the reason can
go. The agent's waiting command, or its rerun, prints the reason when no
answer came, so the agent stops telling you to answer on a phone that
never got the question. Starting a new question clears the reason.

## Why Requests Expire After Four Hours

Four hours after a record last changed, the same command becomes a new
request that needs a fresh answer. An old approval should not let a command
post hours later, when the pull request may have moved on.

Saving the process ID of a new phone question or runner, or dismissing a
request in the popup, does not count as a change. A question or runner
that keeps failing is replaced on every rerun; if that counted, every
rerun would push expiry back and the request would never expire. For the
same reason, dismissing and reopening a request cannot keep it waiting
longer.

## Why Body Files Are Read Once

Agents often pass long text with `--body-file PATH`. The program reads the
file when the request is made and later gives `gh` that saved text, so
editing the file after you approve cannot change what gets posted. `gh`
also reads short options joined to their value, such as `-F/path`. The
program refuses those, so `gh` never reads a body file you did not see.

## Why the Approval Names One PR Number

`gh` picks the pull request of the checked-out branch when a command
names none. An approval can come hours after the request, when the agent
has checked out another branch. So `pde-gh-write` asks `gh` for the
number before it files the request, puts it in the command, and prints
it for the agent. The card shows that number, and the run uses it.
GitHub's adapter looks no number up, so a command filed with
`request github` must hold one.

Three kinds of command are refused, because the program could not name
the pull request that would run. A pull request URL makes `gh` use the
URL's repository, even with `--repo`. An option the program does not
know, before the number, might take that number as its value. A branch
with no pull request has no number to save. The comments on
`targetFlags` in `internal/ghtool/request.go` explain the option lists.

The run also names the repository the card showed to `gh`, in
`GH_REPO`, so a remote changed after the approval does not move the
write. It does not add `--repo` to the command, because `gh` then keeps
the local branch that `--delete-branch` would delete. A `pr create`
gets the repository the same way, and still takes its branch from the
folder when it runs.

## Why the Card Lists the Options

An option can change what a command does. `pr comment --delete-last`
deletes a comment, and `pr merge --admin` merges past branch protection.
So the first line of the card lists every option, and the phone shows
that line whole. The popup's header cuts a long first line short, so
the rows below the title list the options again. A command with more
options than the popup's first screen can show is refused.

Exact states, exit codes, files, and limits are in the
[reference](../reference/requests.md).
