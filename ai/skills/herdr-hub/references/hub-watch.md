# What hub watch does

Read this when you need to know what `hub watch` does, such as why a
worker got a reminder or why `hub next` printed `missed report`.

The watch runs outside every chat and never types into your pane. A
worker that `hub start`, `hub launch` or `hub adopt` recorded owes a
report from its start and from each message you send it. The watch prods
such a worker once per report it owes, after 10 idle minutes: it types a
reminder into the worker's own pane. It marks a blocked worker "needs
you". Each minute it also marks each session on this PC, other than a
hub, that has a flag wait or a saved session question, and clears the
mark of each one that is neither blocked nor has such a wait. So a mark
with no wait behind it goes within two minutes. It leaves a session on
another machine alone, so a mark that `hub flag --machine` set stays. A
job registered with `hub wait`, below, is not such a wait. When a report
waits 10 minutes with no `hub next` line, your next `hub next` prints it
as `missed report <name>`. Only when you are gone does the watch alert
the user's phone. A worker that waits on a long job registers it with
`hub wait` and ends its turn. The watch prods it when the job ends and
never counts it as stalled meanwhile, so you do nothing for it.

## Sessions on another machine

A session started with `herdr --machine <label>` runs on that
machine's Herdr server, and you cannot read its files, so `hub next`
does not see it. Write in its handoff that it ends each turn with its
report. Wait for the turn's end with the first command, in the
background, and read the report with the second:

    herdr --machine <label> agent wait <name> --until idle \
      --until done --until blocked
    herdr --machine <label> agent read <name> \
      --source recent-unwrapped --lines 80

`hub --machine <label> status --run "<run folder>"` lists that
machine's sessions.
