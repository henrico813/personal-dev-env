# The away state

Read this when the user says they are away or back, and when another
session's step depends on whether the user is away.

The away state says whether the user is away, and since when. `hub`
saves one state for the whole machine, and every hub on it reads
that state. So no hub and no worker needs a copy.

## Save it

- When the user says they are away, run `hub away`. It prints
  `Away since 17:51.`
- When the user says they are back, run `hub back`. It prints the
  picks, which `hub picks --help` explains. Show those lines to the
  user.
- Only a hub runs them, and only when the user says so.
- When the user names the time they will be back, save no end time,
  since `hub away` keeps none. The away state ends when the user
  says they are back.

## Read it

Read the away state only on the first line of `hub status`. It says
`user here` or `user away since 17:51`, and gives the date too when
the user went away on an earlier day:

    hub status --run "<run folder>" | head -n 1

A worker reads it with the same command, and saves nothing.

## Keep it nowhere else

Never write the away state, or the time the user will be back, into
`rules.md`, `notes.md`, an auto run's `common.md`, a handoff or any
other file, by hand or with `hub note`. Such a line reaches only that
file's readers, and it stays after the user is back.

- `hub handoff` adds the away state to the next hub's handoff by
  itself, so add none.
- Send no session a message that the user is away. A session whose
  step depends on the away state reads it when that step comes.
- When a worker's step depends on the away state, its handoff names
  `hub status`, never the state.
- When a worker's step waits for the user to be back, tell it with
  `hub send` once `hub back` ran.
