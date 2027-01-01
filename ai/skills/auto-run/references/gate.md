# A worker and the gate

Read this as a worker before the first code review of a card's pull
requests and before your last report. In a review session, read
only the section The review session, and the parts it lists.

Where a project has a gate, a card with built code moves to in-review
only through `hub gate`. `herdr-hub`'s `references/gate.md` says what
the gate checks and what a check profile is. Your part is here: you
run the project's checks, a review session records the code review,
and you move the card. A review session is a session of its own that
you start to review one commit; it builds nothing. In the commands
below, `<KEY>` is the card's key and `<n>` is the session number,
which numbers the card's review sessions from 1 across its pull
requests. Keep the last number used in your status file, so a
session that takes over goes on counting.

Outside an auto run, your hub sends you here. Then:

- The run folder is your hub's, the one your `hub report` uses. The
  PR folder is a folder you make for the card.
- There is no `common.md`. Where this page names one of its
  sections, read that section of [worker-limits.md](worker-limits.md),
  with your hub in place of the auto hub.
- There is no pr-loop.md loop. Its final pass is your run of the
  project's tests, and its Revise is your fix of each required
  change.
- Fix a failed check yourself, with no planner. Skip `plant` lines
  and parking: send a blocker to your hub at once in a `blocked`
  report.

## Contents

- Whether the card has a gate
- The gated worktree
- The gated loop
- Verify
- Start a review session
- The review session
- The correction limit
- Promote
- When a command refuses

## Whether the card has a gate

Before the card's first code review, run:

    hub gate check --run "<run folder>" <KEY>

When it prints only `<KEY> no gate: no check profile`, the card's
project has no gate. Skip the rest of this page then: run no other
`hub gate` command, follow the loop as pr-loop.md gives it, with
reviewers you start yourself, and leave the card's move to your hub.
When it exits 0 and prints `<KEY> gate` and the gate rules, the
project has a check profile, and the rest of this page applies.
Any other result, such as a nonzero exit or a `hub` with no `gate`
command, does not mean no gate. It means a broken tool, a blocker
as Start a review session says for one.

## The gated worktree

`hub gate` checks one worktree per card: the one you first run
`hub gate verify` in. That first verify ties the card to the folder,
and no command of yours unties it while the folder exists. So run
your first verify only in the worktree of the last pull request of
the card's stack, once that pull request is built, since its branch
holds its parents' changes. With several stacks, gate the one with
the most pull requests, or on a tie the one whose first pull request
the roadmap page lists first. Name that stack first in your last
report, so `hub report` records its worktree, as common.md's
Reporting says. That last pull request is the gated pull request.

Every other pull request of the card follows the loop as pr-loop.md
gives it, with reviewers you start yourself, and nothing records its
review. The gate keeps one worktree per card, so it can check only
one stack. The other stacks still get their code reviews, and the
user reviews each of their pull requests.

## The gated loop

The gated pull request runs the loop's steps 4 to 6 in this order
instead. The final pass comes first, since a `FAIL` line found after
an approved review needs a fix commit, and then a new verify and a
new review session:

1. Final pass, as the loop's step 6 says.
2. Verify, as below.
3. Code review by a review session, in place of reviewers you start
   yourself.
4. Revise, as the loop's step 5 says. A fix commit starts this list
   again for the new commit.

When an approved review adds `plant` lines, run build.md's Put back
the bugs on them before Ship. A `FAIL` line then needs a fix commit
and this list again. It costs no correction round, since only a
review that asks for changes counts one, as The correction limit
says.

## Verify

Run verify with every change committed and the branch on its
parent's tip, since a rebase or a carry after it voids the checks:

    cd <gated worktree> && hub gate verify --run "<run folder>" <KEY>

It runs each command of the project's check profile on the commit at
HEAD. When every check passes, it prints `ok CMD` for each, then
`<KEY> verified` and the tree hash cut to 12 characters. A tree here
is the files of the commit at HEAD. The checks can take many
minutes, so start verify as a long job from a script that writes its
output and exit code to the summary file, as common.md's Reporting
says. When a check fails, verify prints only a refusal that exits 3,
with `N of M checks failed` and the path of the log, which shows the
check that failed. Send it to a new planner as a fix, as the final
pass does with a `FAIL` line.

## Start a review session

A subagent cannot record a review, and neither can you, since the
gate refuses a review from a session that worked on the card. So a
new session runs each code review of the gated pull request, once
verify passed:

1. Write its handoff with prompts.md's Review session.
2. Pick its model with `pde_route.py` as an `orchestrator` job, as
   `model-routing` says, since it directs the reviewers.
3. Start the watch on its result file first, as common.md's
   Reporting says for a long job:

       hub wait --run "<run folder>" <your agent name> \
         --file <PR folder>/gate-review-<n>.txt --deadline 90

4. Start it as `<key in lower case>-review-<n>` from the gated
   worktree, since `hub launch` opens the session in the current
   folder. Then keep building your other stacks, and end your turn
   when none can go on:

       cd <gated worktree> && hub launch --run "<run folder>" \
         <name> <handoff> --model <model>

Never close the session's tab; the hub closes it. When the watch
prods you, read the result file:

- Its last line is `exit 0`: the review is saved. Read it in
  `<PR folder>/code-review-<n>.md`. A line `correction limit reached`
  above the last one ends the fix loop, as The correction limit says.
- Its last line is another `exit`: the gate refused, and the session
  could not fix it. Find the refusal's second line in When a command
  refuses.
- Its first line is `blocked`: the session could not review, and its
  reason follows. When the cause is yours to fix, such as a commit
  it could not find, fix it and start session `<n+1>`. Else it is a
  blocker.
- No file when the deadline passes: read the session's state with
  `hub status --run "<run folder>"`. While it still works, run the
  watch again. When it stopped, start session `<n+1>` once. When
  that one leaves no file either, it is a blocker.

A blocker on this page, from `hub gate check` to the last review,
is a broken tool, as build.md's Build the PR says for a failed build
step. Stop the gated stack's pull requests that have not shipped,
put the error on the item's page as a blocking question, and write
it in your status file. Keep building your other stacks. When no
stack can go on, send the `blocked` report, even when other stacks
shipped, and end your turn, as common.md's Reporting says.

## The review session

You review one commit of one pull request, and you are no worker:
never edit the worktree, commit, push or install. Write only the
files your handoff names.

Read only these parts: The run, Every agent and the Subagents item
on the `skills loaded` line, in the rules file your handoff names;
this section; and prompts.md's opening and its Code review. Outside
an auto run, the rules file is worker-limits.md, whose The run holds
no rules.

1. Start the reviewers your handoff lists as subagents, with
   prompts.md's opening and its Code review. Pick each one's model
   with `pde_route.py` and the job kind its Reviewers line names, as
   `model-routing` says. In an auto run, follow the model rules in
   common.md's The run too. Before you trust a report, check
   its `skills loaded` line, as the item on that line in common.md's
   Subagents says.
2. Check each required change a reviewer asks for against the code,
   or with the one test it needs. Drop a false one and say why, so
   it costs the worker no correction round.
3. Merge the reports into one review in
   `<PR folder>/code-review-<n>.md`, required changes first. It starts
   with this header:

   ```yaml
   ---
   status: checkpoint
   summary: "Code review <n>: approved"
   review: { verdict: approved, commit: "<full hash>", p0: 0, p1: 0 }
   ---
   ```

   `status` is `checkpoint`, since `completed` needs a check that
   exited 0 and a review runs none. `verdict` is `approved` when no
   required change is left, else `changes_requested`. `commit` is
   the full commit ID your handoff names; check first that
   `git -C <worktree> rev-parse HEAD` prints it. `p1` counts the
   required changes. `p0` counts those of them that would lose or
   change the user's data, leak a secret or break the build.
4. Send the review from the worktree your handoff names, since
   `hub report` records a worktree's files only when it runs there:

       cd <worktree> && hub report --run "<run folder>" \
         <PR folder>/code-review-<n>.md

   It prints `report <your name> written` once the report is saved.
   When it refuses the header, fix what its line names and send it
   again. Never add `--raw`: it sends no `review` block. Do not go on
   to step 5 until the report is saved.
5. Record the review:

       f=<PR folder>/gate-review-<n>.txt
       cd <worktree> && hub gate review --run "<run folder>" <KEY> \
         > "$f.part" 2>&1
       echo "exit $?" >> "$f.part"

   A saved review prints `<KEY> review saved`. When it refuses with
   `no review in your newest report`, `review names no full commit ID`
   or `reviewed commit not in the card's worktree`, fix the header
   and run steps 4 and 5 again. `<KEY> review already recorded`
   means the gate already saved your newest report, such as when
   step 5 runs twice after one step 4. It changes nothing and is no
   refusal.
6. As your last act, move the `.part` file to
   `<PR folder>/gate-review-<n>.txt`, whatever its last line is, and
   end your turn. The worker wakes on that file.

- Put the `review` block in every report you send, since the hub
  closes a review session only after a report with that block.
- When you cannot review, such as when the commit is missing, send
  a report as step 4 says, with `status: blocked` and
  `review: { verdict: blocked }` in its header, and the reason below
  it. Leave out `commit`, `p0` and `p1`: you reviewed no commit, and
  `hub report` needs none of them. Run no `hub gate review`. Write
  `blocked` and the reason to `"$f.part"` instead, and move it into
  place as step 6 says.
- Run no other `hub gate` command.

## The correction limit

A correction round is one review that asks for changes, followed by
your fix. An approved review counts none. The gate ends the fix loop
at the second review that asks for changes: its result file holds
`correction limit reached`. So you get one correction round: after
the first review that asks for changes, the fix commit, then The
gated loop again with session `<n+1>`. When you drop every required
change as false, no commit follows. Start the next session on the
same commit then, with the dropped findings and your reasons on the
handoff's `Known:` line. The gate saves its review in place of the
first one, since its report is newer. When it asks for changes too,
it is the second review that does, so it ends the fix loop.

The line also prints when a review asks for changes on the same
files, with the same `p0` and `p1`, as the review before it. Either
way the review is saved, and the fix loop for the gated pull request
ends. Write the open findings to your status file and the item's
page. It is a blocker, as Start a review session says for one. Name
`correction limit reached` and the open findings in the `blocked`
report, since the hub acts on that line. Never ask anyone to reset
the correction rounds; the user does that after reading the
findings.

## Promote

Move the card yourself. In an auto run, do it in Your last report,
once every pull request of the card has shipped, is held or is
parked. Outside one, do it once the gated pull request is open:

    cd <gated worktree> && hub gate promote --run "<run folder>" \
      <KEY> --review

It prints `<KEY> moved to in-review`.

- In an auto run, add `--why "<reason>"` with the reason line the
  auto hub gave your card's move to active, such as
  `auto run <N>, approved <time>`. The card's Log holds it. The move
  then passes a full in-review stage, as the run's approval allows.
- Outside an auto run, pass no `--why`. A full in-review stage then
  refuses with `card`'s message. Report it; the card stays active.
- ship.sh's squash keeps the files, so a gate that passed before Ship
  still holds. A rebase or a carry does not: after one, run The
  gated loop again before you promote.
- After the card moves, add the user's one next step as its `next:`
  note, such as `card note <KEY> "next: review the pull request"`.
- A card with nothing built, such as one whose plan parked before
  any build, has no gated worktree. Run no `hub gate` command for
  it, and say in your report that it waits with nothing built. Your
  hub moves it with `card move`, as `herdr-hub`'s gate.md says.
- When the gated pull request parked after its build and before an
  approved review, run no promote. The card stays active, and its
  question already keeps it in `hub waiting`. Say so in your report.
- When the card's other pull requests are built but the gated pull
  request parked before its build, no verify ran yet. Run no promote
  and no `card move`; the card stays active. Name the parked pull
  request in your report. Promote once it is built and passes the
  gate.

## When a command refuses

A refusal exits 3. Its first line is `hub: <KEY>` with the gate
rule's name, or with `verify refused`, `review refused` or
`promote refused`. The second is the refusal's text. Lines such as a
path or a hint can follow it. Find the second line below and do what
its row says. Send a refusal the table lacks to your hub in a report.
A refusal is never a reason to move the card another way, as
common.md's Limits says.

| Second line | What to do |
| --- | --- |
| `N of M checks failed` | Fix the check the log names, as Verify says. |
| `card`'s message, after `promote refused` | Do what Promote says for a full in-review stage. |
| `not in a worktree`, or `gated on another worktree` | Run the command in the gated worktree. The second refusal prints the path the card is tied to. When that path is not the worktree of the gated stack's last pull request, it is a blocker, as Start a review session says for one, since no command of yours ties the card to another worktree. |
| `worktree has unsaved changes`, or `files changed during the checks` | Find what wrote the files. A change the pull request needs goes through the loop as a fix; remove anything else. After a commit, run The gated loop again; else only verify. |
| `checks is empty for <name>`, `check profile does not parse` or `gate record does not parse` | Never edit the file it names. It is a blocker, as Start a review session says for one. |
| `checks not passed on this tree` | Run verify on the commit at HEAD. |
| `no approved review on this tree` | Start a review session for the commit at HEAD. |
| `no verify yet` | Run verify, then start a new review session. |
| `reviewer is the worker` | The review session ran verify, or was started under a name other than `<key in lower case>-review-<n>`. Start a new review session with that name. |
| `review came from unsaved changes` | Clean the worktree as the second row says, then start a new review session. |
| `answer not yet used` | The user answered a question on the card after your last report. Act on the answer, then send a `checkpoint` report that says what changed. When it changed code, run The gated loop again. |
| `not active (<stage>)` | Report the line to your hub. |
