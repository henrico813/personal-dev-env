# Waiting for the run's approval

The front hub reads this page when `hub auto approve`, which asks the
user to approve the run, exits non-zero, when the user answers the
briefing in chat, or when the user asks for another list or tier. The
auto run folder is the `<run folder>` of that command. The `auto`
section of `hub/docs/reference/commands.md` says how the command
waits, which requests it reuses and what each exit means.

## Run the command

Give the command a tool timeout of three minutes. It can read the
board for half a minute and then waits up to 90 seconds for the
answer. A command your tool stops prints nothing; run it again then.

For each exit but 0, the command prints one line that starts with
`hub: `, called the line here. Only exit 0 comes with `approved.md`,
so never start the run after another exit. Here exit 3 means no
answer yet, unlike in `hub auto check`, where it means the list has
problems.

- 1: do what the line says, then run the command again.
- 2: no request reached the user. Fix what the line names. After an
  edit to `run.md`, check it with `hub auto check`, send the briefing
  again and run the command again. A line that holds `approved.md
  holds another list` means `run.md` changed after the yes; a new
  list needs a new run folder.
- 3: the user has not answered. When the line gives a
  `pde-pr-approve` command, pass it on to the user, who answers in a
  terminal with it. Then end your turn with no further chat message,
  and run the command again later, or when the user says they
  answered. Later status updates list the approval as still waiting,
  as `status-updates` says.
- 4: the user said no. See "A no or a cancel".
- 5: the user said yes, but `approved.md` was not written. Do what
  the line says; a rerun asks the user again.
- 6: the write of `approved.md` was cut off. Run the command again.

Run the command again when the user says the request is gone, since
a request expires four hours after it is filed and nothing says so.

## A no or a cancel

On exit 4, ask the user what to change. Edit `run.md` by the answer,
check it with `hub auto check`, send the briefing again, and run the
command again. When the user wants no run, start nothing, and ask
them to decline a request that still waits. Leave the run folder;
without `approved.md`, no hub treats it as an auto run.

## A yes in chat

A yes in chat approves nothing, so run the command again. When it
exits 3 again, tell the user once for that message that the run waits
for their answer to its approval request. Give them the
`pde-pr-approve` command when the line gives one. Otherwise say they
answer in the Herdr popup or in Moshi.

## Another list or tier

A change of tier is an edit to `run.md` too. Edit and check it, send
the briefing again, and run the command again. That files a new
request with the same run number. Ask the user to decline the older
request, so only one waits, and say which cards or tier the new one
shows. A yes to the older request writes no `approved.md`, since
`run.md` no longer holds its text, so it needs no action.
