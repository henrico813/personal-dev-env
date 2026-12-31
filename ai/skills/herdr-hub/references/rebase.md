# Rebase needed

Read this when `hub next` prints a `rebase needed` line.

The line reads `rebase needed <KEY>: behind by N` or
`rebase needed <KEY>: conflict (N files)`. The branch of card
`<KEY>` lacks N commits of the repository's default branch, or N of
its files conflict with that branch in their text. `hub next --help`
says when the line comes and what its check reads. It comes only
while a session works on the card on this PC, and waits while no
open run has that session. No second line comes for the same commit
of the default branch, even after you send. A line for a newer
commit makes the earlier one out of date, so act on the newest.

Act by the case:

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
  files conflict in text, so the hub has no step. `hub next --help`
  says where the user sees it.
