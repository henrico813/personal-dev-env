# Waiting for the run's approval

The front hub reads this page when `hub auto approve`, which asks the
user to approve the run, exits non-zero, on a late yes, when the user
answers the briefing in chat, or when the user asks for another list
or tier. The auto run folder is the `<run folder>` of that command.

## How the command waits

For a new request, the command first reads the board with
`card list`, which can take half a minute. It then waits up to 90
seconds for the user's answer. Give it a tool timeout of three
minutes, since that covers both with time to spare. A command your
tool stops prints nothing, unlike exit 1; run it again then.

For each exit but 0, the command prints one line that starts with
`hub: `, called the line here. While the request has no answer, after
exit 3 or 1, a rerun reads that same request, so the user is not
asked twice. After exit 2, 4, 5 or 6 the request is over, and a rerun
files a new one. An edited `run.md` always gets a new one.

The run's approval request also expires four hours after it is
filed, and nothing tells you or the user. A rerun then files a new
request and waits as the first ask did. Run the command again when
the user says the request is gone.

## What each exit means

Here exit 3 means no answer yet, unlike in `hub auto check`, where it
means the list has problems. Only exit 0 comes with `approved.md`, so
never start the run after another.

- 1: the approval program is missing, failed or was stopped. Do what
  the line says, then run the command again.
- 2: the folder was refused, the list failed its check, or the
  request was refused, so no request reached the user. Fix what the
  line names. After an edit to `run.md`, check it with
  `hub auto check`, send the briefing again and run the command
  again. A line that holds `approved.md holds another list` means
  `run.md` changed after the yes; a new list needs a new run folder.
- 3 and 4: no answer yet, or the user said no. See the sections below.
- 5: the user said yes, but `approved.md` was not written. Do what
  the line says; a rerun asks the user again, as after exit 6.
- 6: the write of `approved.md` was cut off. Run the command again.

## No answer yet

The exit 3 line names the folder you passed as `--hub-run`. When that
is not your own run folder, run the command again with yours. When
the line says `No hub next watches` that folder, start one as
`herdr-hub`'s Wake on news says, since only your `hub next` tells you
of a later yes.

When the line holds `the phone question failed`, tell the user so.
Give them the `pde-pr-approve` command when the line gives one, which
answers the request in a terminal. Otherwise tell them the run waits
for their answer in the Herdr popup.

Then end your turn with no further chat message. Later status updates
list the approval as still waiting, as `status-updates` says.

## A late yes

Your `hub next` prints a line that starts `auto run approved in` and
names the auto run folder. Run the command again with that folder as
`--run` and your own run folder as `--hub-run`. On exit
0, start the run as "Start the run" says. Its `herdr workspace list`
check starts nothing once the run has started, so a repeat is safe.

A hub handoff keeps your run folder, so the new hub gets that line;
name the auto run folder in the handoff and say its request waits. A
hub with another run folder reruns with its own, which reads the same
request, since `request` finds it by the folder and the file.

## A no or a cancel

On exit 4, ask the user what to change. Edit `run.md` by the answer,
check it with `hub auto check`, send the briefing again, and run the
command again. When the user wants no run, start nothing, and ask
them to decline a request that still waits. Leave the run folder;
without `approved.md`, no hub treats it as an auto run.

## A yes in chat

After a yes in chat, when the rerun exits 3 again, tell the user once
for that message that the run waits for their answer to its approval
request. Give them the `pde-pr-approve` command when the line gives
one. Otherwise say they answer in the Herdr popup or in Moshi.

## Another list or tier

A change of tier is an edit to `run.md` too. Edit and check it, send
the briefing again, and run the command again. That files a new
request with the same run number. Ask the user to decline the older
request, so only one waits, and say which cards or tier the new one
shows.

Only the newest request's yes starts the run. A yes to an older one
writes no `approved.md`, since `run.md` no longer holds its text, and
`hub next` prints no line for it. An answer there needs no action.
