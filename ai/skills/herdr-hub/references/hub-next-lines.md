# Hub next lines beyond Wake on news

Read this when `hub next` prints a line that SKILL.md's Wake on news
does not list, or when a session runs on another machine.

## Contents

- [The lines](#the-lines)
- [Sessions on another machine](#sessions-on-another-machine)

## The lines

- `not sent <name>: <reason>`: Herdr turned a held message down, or
  the session is gone. The message stays in a `.notsent` file in
  `<run folder>/sends/`. Check the session, and send it again. Once
  you have sent it again, or decided not to, delete that `.notsent`
  file, since the session waits on you while it stays.
- `unsure <name>: <reason>`: a held message may have arrived. Handle
  it as an `unsure` send, as [send-results.md](send-results.md) says.
- `timed message to <N> sessions: <path>`: a message stored with
  `hub at` has reached its time and is held for N sessions. `<path>` is
  the `--file` given to `hub at`. A session that is gone or turns it
  down gets its own `not sent` or `unsure` line.
- `board over its limit: active N of 16, in-review N of 12`: the cards
  now in active or in-review passed that stage's limit. Tell the
  user at once, with the board line, and propose cards to pause as
  SKILL.md's Cards says. Start no todo card until both counts are
  back within their limits or the user says to go on.
- `pr check failed <KEY> PR #<N>`: the checks of a pull request that
  card `<KEY>` links now fail. Send the card's worker a message with
  `hub send` that names the pull request, so it reads and fixes its
  checks. When the pull request is on the review list, send it back
  as SKILL.md's Merges says. The line comes only while a session
  still works on the card. A session that waits to be closed or
  parked does not count. The line also waits for the `prs` job or
  the user's `prs` screen to refresh the saved list, so the checks
  may have failed some minutes ago.
- `request finished <ref> <state>: <summary>`: an approval request
  that you or a session of this run filed is no longer open, so stop
  listing it as waiting on the user. `hub requests` shows it under
  `<ref>` for a day while its session lives. The line may never come,
  such as for a request filed and answered within a minute, so check
  `hub requests` for each request you wait on. An auto hub follows
  the `auto-run` skill instead of each "tell the user" and "ask the
  user" below, since its end brief lists each request's state. By
  `<state>`:
  - `ran`: when you filed it, act on the result yourself, such as
    the steps after a merge that the "A merged pull request" item of
    SKILL.md's Reports from sessions lists. Otherwise,
    when the session has not reported the result, tell it with
    `hub send` to read the result.
  - `interrupted`: check whether the change happened, such as whether
    the pull request merged. When it did not, tell the user which
    change did not happen. File nothing again, since the
    `pull-request` skill says this result is final. In an auto run,
    `ship.sh` also refuses to file it again.
  - `expired`: in an auto run, only the auto hub queues it again, as
    the `auto-run` skill says. Outside an auto run, when you filed
    it, ask the user whether to file it again. Otherwise tell the
    session with `hub send`.
  - `declined`: when you filed it, tell the user what stays undone.
    Otherwise tell the session with `hub send`.
  - `needs a newer hub` or `unknown version`: handle it as
    [request-states.md](request-states.md) says.
  - Any other state, such as `running`: tell the user.
- `capacity available: N of M active, R ready`: active has room
  again, or a todo card became ready while it had room. A ready card
  is a todo card with criteria that waits on no unfinished card.
  Every running hub on this PC gets the line, so another hub may
  take the room first. A hub that runs no auto run starts a card as
  SKILL.md's Cards says. An auto hub starts no card outside its own
  run's list. It starts the next card of its run that has not
  started: it works out the card's stack and starts its worker, as
  The auto hub section of the `auto-run` skill says.
- `rebase needed <KEY>: behind by N` or
  `rebase needed <KEY>: conflict (N files)`: the branch of card
  `<KEY>` lacks N commits of the repository's default branch, or N of
  its files conflict with that branch in their text. The `hub next`
  section of `hub/docs/reference/commands.md` says when the line
  comes and what its check reads. It comes only while a session
  works on the card on this PC, and waits while no open run has that
  session. No second line comes for the same commit of the default
  branch, even after you send. A line for a newer commit makes the
  earlier one out of date, so act on the newest. Act by the case:
  - Only behind: do nothing, whatever the card's stage. The
    [merge worker](merge-worker.md) merges the pull request's base in
    at merge time. That base is the default branch, or the parent
    branch of a stacked pull request.
  - No session works on the card any more, such as one parked since
    the line came: send nothing. The merge worker reports the
    conflict at merge time, and merge-worker.md says what to do.
  - A text conflict: send the card's worker, the session named after
    the card in `hub status`, the message below with
    `hub send --file`, as SKILL.md's Send to a session says. Send it
    as it is: the worker fills in `<remote>` and `<branch>`. A rebase
    rewrites commits that a reviewer or a child branch may already
    have, so the message asks for a rebase only on a branch that is
    not pushed and that no branch stacks on. It asks for the checks
    again, since the new commits change what they ran on.

    ```text
    New commits on the default branch conflict with your branch, or
    with a branch stacked on it. In your worktree, the branch is not
    pushed when `git ls-remote --heads <remote> <branch>` prints
    nothing, and no branch stacks on it when
    `git for-each-ref --contains HEAD refs/heads` lists only your
    branch. When both hold, rebase onto the default branch.
    Otherwise merge the default branch in as a new commit, as the
    Update section of the pull-request skill says. Before you push a
    commit that settles the conflict, get the privacy review of
    pull-request Guardrail 5, a check for private data. If you
    already ran the branch's checks, such as its tests, run them
    again.
    ```

  - A text conflict in an auto run: in place of the message, the
    auto hub asks the card's worker with `hub send` to merge the
    default branch in. The worker runs "Carry a parent's commit to a
    child" in the `auto-run` skill's build.md, with the default
    branch as PARENT. After the pull request opens, a new session
    does that work, not the one that built it. The auto hub starts
    it with `hub launch`, as pr-loop.md's "After a pull request
    opens" says. That merge is no hand fix: `planner export` writes
    its files from the card's plan. When the plan no longer applies,
    the worker parks the pull request, which stops it and its
    children until the hub answers, and reports it as a question.
  - A text conflict on a stacked branch, a child branch built on a
    parent branch as `pull-request`'s Update says: send the message
    to the parent's worker first, even when only the child's line
    came, since the child gets the default branch's commits through
    its parent. Ask the child's worker which card's branch it builds
    on; that card's worker is the session named after it in
    `hub status`. A parent with no conflict merges the default
    branch in cleanly. Once the parent's worker reports its new
    commit pushed, send the child's worker the message with each
    "the default branch" changed to "your parent branch". Its rebase
    choice stays, onto the parent branch.
  - A conflict that no rebase can settle, such as one in a binary
    file: the branch gets no `rebase needed` line, even when other
    files conflict in text, so the hub has no step. The same page of
    `commands.md` says where the user sees it.
- `card open after merge <KEY>: <why>`: a pull request of card
  `<KEY>` merged, and `card merged` left the card in its stage.
  `<why>` lists what holds it, joined by commas, such as
  `2 unticked in Acceptance Criteria` or `<URL> is open` for another
  pull request of the card. For an open pull request, do nothing,
  since its merge runs `card merged` again. For unticked criteria,
  read the merged pull request, the card's `criterion N:` notes with
  `card show KEY`, and the worker's last report when this run folder
  has it. Tick each criterion that one of them shows was checked, as
  [tick-criteria.md](tick-criteria.md) says. Then run
  `card merged <URL>` again, with the URL from the card's newest
  `card merged` Log note. It moves the card to `done` once no box is
  unticked. When a criterion needs the user, or nothing shows it was
  checked, leave it unticked. Move the card to `in-review` when it is
  in another stage, and add a `next:` note that names the criterion,
  as SKILL.md's Cards says, so the user sees it on the review list.
  The line prints again for a card that is still open:
  - when its `<why>` changes;
  - once in each new hub run.
  A `next:` note newer than the merge stops it until another merge
  leaves the card open.
- `no hub handoff for <old> -> hub adopt <old>`: an older hub of this
  run is still open, and no `hub handoff` started you from it. Run `hub
  adopt --run "<run folder>" <old>`. It writes the old hub's review
  handoff. When the `hub` command cannot read the old hub's session,
  such as a Claude Code session, it prints `no session review: hub
  cannot read this hub's session` and writes none, so that hub gets no
  review. Once the old hub is idle, `hub next` lists it as `to-close`,
  and `hub clean` closes its tab. In an auto run, the front hub also
  adopts the run's auto hub once the run is over, as the `auto-run`
  skill says.
- `no report from <name> after a prod`: the watch prodded `<name>`
  once for a report it owes, and it sat idle 10 more minutes without
  it. The watch prods it no more for that report, and `hub next`
  skips the line once `<name>` has reported since. Read its last
  reply in its pane, then send it what it needs with `hub send`, or
  ask the user when you cannot tell what it waits on.
- `review started <name>`: with `--start-reviews`, the old hub's
  session review now runs. Bring its pick list to the user when it
  reports.
- `review not started for <old>: <reason>; start it from <file> with
  herdr-handoff`: `hub next` tries no more. Start that review with
  `herdr-handoff` from that file.
- `hand off now: hub at <N>k`: your context passed 150k. Hand off
  the hub now, as SKILL.md's Hand off the hub says.
- `timeout`: only an auto hub gets it, from the `--timeout` that
  `auto-run` gives as a timer. Start it again and tell the user nothing.
- `replaced by a newer hub next`: start nothing, since a newer
  `hub next` runs.
- `hub next stopped with no news after 3 restarts in a minute
  (<reason>); check hub status, then run hub next again`: only a
  regent hub gets it. Regent restarted a `hub next` that ended with no
  news 3 times in a minute, then gave up. `<reason>` is the last line
  of the last run's error output, and the line has no `(<reason>)`
  when that run printed none. Start `hub next` again once. If it stops
  again, tell the user.

## Sessions on another machine

A session started with `herdr --machine <label>` runs on that
machine's Herdr server, and you cannot read its files, so `hub next`
does not see it. Write in its handoff that it ends each turn with its
report. Learn of the turn's end with one background command, which
waits for a Herdr agent state, not a card stage. Read the report with
the second:

    herdr --machine <label> agent wait <name> --until idle \
      --until done --until blocked
    herdr --machine <label> agent read <name> \
      --source recent-unwrapped --lines 80

`hub --machine <label> status --run "<run folder>"` lists that
machine's sessions.
