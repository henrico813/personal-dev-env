# Waiting for the run's approval

The front hub reads this page when `hub auto approve`, which asks the
user to approve the run, exits non-zero, when the user answers the
briefing in chat, or when the user asks for another list or tier. The
auto run folder is the `<run folder>` of that command. This page says
what you do after each exit. For the facts behind it, such as when
a rerun reads the same request and when it asks the user again, read
`hub auto --help`.

## Run the command

Give the command a tool timeout of three minutes, which leaves time
to spare. It can read the card board with `card list` for half a
minute, then waits up to 90 seconds for the answer. A command your
tool stops prints nothing; run it again then, which reads the same
request.

For each exit but 0, the command prints one line that starts with
`hub: `. This page calls it the line; it names the next step. Only
exit 0 comes with `approved.md`, so never start the run after another
exit. Here exit 3 means no
answer yet, unlike in `hub auto check`, where it means the list has
problems.

- 1: the approval program is missing, failed or was stopped. Do
  what the line says, then run the command again.
- 2: no request reached the user. Fix what the line names. After an
  edit to `run.md`, check it with `hub auto check`, send the briefing
  of step 6 again and run the command again. A line that holds
  `approved.md holds another list` means `run.md` changed after the
  user's yes. The user approved the older list, so a new list needs a
  new run folder, made as step 1 makes one.
- 3: the user has not answered. Tell the user the run waits for
  their answer in the Herdr popup or in Moshi. When the line gives a
  `pde-pr-approve` command, also give them that command, which
  answers in a terminal. Then end your turn with no further chat
  message, since the briefing already asked. Run the command again
  when the user next writes, or when they say they answered. No
  `hub next` line comes for a later yes. Later status updates list
  the approval as still waiting, as `status-updates` says.
- 4: the user said no. See "A no or a cancel".
- 5: the user said yes, but `approved.md` was not written. Tell the
  user, and do what the line says. A rerun asks the user again, so
  they answer a second request.
- 6: the write of `approved.md` was cut off. Run the command again,
  which asks the user again.

Run the command again when the user says the request is gone, since
a request expires four hours after it is filed and nothing says so.

## A no or a cancel

On exit 4, ask the user what to change. Edit `run.md` by the answer,
check it with `hub auto check`, send the briefing again, and run the
command again. When the user wants no run, start nothing, and ask
them to decline any request that still waits, in the Herdr popup or
in Moshi. Leave the run folder as it is; without `approved.md`, no hub
treats it as an auto run.

## A yes in chat

A yes in chat approves nothing, so run the command again and act on
its exit as above. On exit 3, tell the user once for that message
that the run waits for their answer to its approval request.

## Another list or tier

A change of tier is an edit to `run.md` too. Edit and check it, send
the briefing again, and run the command again. That files a new
request with the same run number. Ask the user to decline the older
request, so only one waits, and say which cards or tier the new one
shows. A yes to the older request writes no `approved.md`, since the
adapter checks that `run.md` still holds the list the user saw. So
that yes needs no action.
