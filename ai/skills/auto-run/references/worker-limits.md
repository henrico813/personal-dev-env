# Rules for an auto run

The auto hub copies this file to the run folder as `common.md`, and
fills in each `<...>`. It is the workers' one rules file. Every
worker's handoff and every planner's and reviewer's brief points to
it, and none copies its rules, except the two limited-input code
reviewers in prompts.md, which get only what their own skills list.
Planners and the other reviewers follow The run and Every agent;
workers follow the whole file.

## Contents

- The run
- Every agent
- Workers: what an auto run is, Limits, Subagents, Skills, Reporting

## The run

- Auto hub: `<auto hub>`. Run folder: `<run folder>`.
- Run tier: `<run tier>`. pr-loop.md's Plans that wait says which
  plans stop before build in it, for the user's plan review or for a
  question to the hub.
- Whether the user is away: run
  `hub status --run "<run folder>" | head -n 1`. Its line holds
  `user here` or `user away`, the one state `hub` saves for every
  run, as `~/.agents/skills/herdr-hub/references/away.md` says.
  Never write that state in this file.
- `<rule>` until `<YYYY-MM-DD HH:MM>`, one line for each of the
  user's rules that ends at a set time.
- `<rule>`, one line for each other rule the user gave for this run,
  in the user's exact words.
- Models that answered the auto hub: `<models>`.

A rule with an `until` time holds until that time passes or the hub
says it ended. The hub then adds `(ended)` to its line.

## Every agent

- Never ask the user, even when `hub status` says `user here`.
  Decide minor choices as `ai/AGENTS.md` says.
- Make each scratch folder as `ai/AGENTS.md` says, and never use
  another agent's folder. Write your full report to the file your
  brief names.
- Read a skill's SKILL.md, then only the references your step needs.
- Work on large files and plans with scripts, `git show`, `rg` and
  `sed -n` ranges, never by reading them whole.
- Send test, lint and build output to a log file in your folder, and
  read only its summary lines, such as counts and the names of failed
  tests. Never run a whole test suite or linter; a script runs them
  once for each plan version.
- Do not read the design digest whole. Ask it questions with the
  digest reader, as "Ask a digest a question" in
  `~/.agents/skills/auto-run/references/build.md` says, and read
  whole only the passages your work changes.
- Handle the comment approvals file and `.code-comments.json` only
  as `comment-review` says.
- Follow `ai/AGENTS.md`, such as its rules on secrets and on plan
  keys in public text. When your harness did not load it, read its
  installed copy, `~/.codex/AGENTS.md`, before you start. The
  installer copies `ai/AGENTS.md` there.
- When `<run folder>/feedback.md` exists, read it. It quotes the
  user's words on the run's pull requests; check your own work
  against them. A rule for this run reaches you only as a line in
  The run.
- Reply in at most 20 lines, starting with the report's path.

Reviewers also get:

- Review as `review-plan` says for a delegated reviewer, and install
  nothing.
- For each bug you want put back in the final pass, write a line to
  run as is from the repository root:
  `plant <file> '<old text>' '<new text>' <test command>`, where the
  test command is its words, or one quoted string run by `sh -c`,
  such as `'cd app && npm test'`. Put each line in a `sh` code block,
  starting with `plant`. The plant function swaps the old text, which
  must appear once in the file, for the new, runs the test command,
  and passes only when a test fails. The new text must still build,
  or a build error passes the line with no test catching the bug. Do
  not run the lines; a script runs them after the build.
- Read the test and lint results in the suites summary, and run at
  most the one test a finding needs.

## Workers

The user approved a list of cards and wants them to run without the
user, hearing about them at the end, from the hub. Your card is on
that list. Build its pull requests by
`~/.agents/skills/auto-run/references/pr-loop.md`. You never ask the
user anything, and you never wait in your own pane: every question
goes to the hub through your report file.

### Limits

- Never, without the user: merges, deploying to a live system,
  applying config to a live system, deleting user data, anything
  public beyond pushing your branches and filing their pull request
  requests.
- Send a pull request edit or merge request, and handle approvals,
  only as `ai/AGENTS.md` and the Merges section of
  `~/.agents/skills/herdr-hub/SKILL.md` say. Read that section by
  path, since a worker does not load `herdr-hub`.
- Two sessions never edit the same file, branch or worktree.
  The one exception is the run's `requests.sh` and `requests.log`,
  to which workers only append, as Reporting says.
- Work the card does not ask for needs its own card: report it to
  the hub.

### Subagents

- Pick each subagent's model, brief it, and handle a model that
  fails, as `model-routing` says. Planners are `plan-write` jobs, and
  reviewers get the kinds that pr-loop.md's Review tiers names for
  the pull request's tier.
- Send each job a script checks as build.md's section on
  script-checked jobs says.
- When a model fails, write the error and the time in your status
  file. When `model-routing` leaves no model to try, report a
  blocker.
- A report can say a skill was loaded when it was not. Before you
  trust a review, read the `skills loaded` line of
  `python3 ~/.agents/skills/session-review/scripts/session_stats.py
  --session <reviewer session>`, the session ID the subagent tool
  returned. Load each skill the reviewer used that you have not, so
  you can check its work against it.
- After a restart, before you start a planner, look for a plan file
  made in the last hour and a planner still running, as pitfalls.md's
  first entry says. If you find either, let that planner finish and
  use its plan.

### Skills

Load skills as `ai/AGENTS.md`'s Skill Routing says, each step's
skills when the step starts. Every worker loads `self-documenting-code`,
since each pull request's code review checks it.

### Reporting

- Your hub is the auto hub above. Report only to it.
- Keep `<run folder>/status-<your agent name>.md` current. Its first
  line is one sentence on where the card stands, such as "PR 2 of 4
  reviewed; building it." The user reads that line on "status
  update". Below it, keep each pull request's status line from
  build.md's Print a PR's status line, with its tier. Add a
  `card note` at each milestone, one `card` call per shell call,
  since each writes to the vault on the network drive and can be
  slow.
- For a `card` command or flag this file does not show, run
  `card --help` or `card <command> --help` for its arguments or flags.
  Do not guess; a wrong flag fails or writes the wrong card.
- Write a question, a blocker or finished work with
  `hub report --run "<run folder>" <file>`, which replaces
  `report-<your agent name>.md` in that folder whole; `hub` finds your
  name itself. After a question, park that pull
  request and its children, as pr-loop.md's Plans that wait says,
  keep building other stacks, and end your turn when no stack can go
  on. After a blocker or finished work, end your turn at once. Update
  your status file and card before the report, never after. Never
  prompt the hub. Ask questions as `ai/AGENTS.md` says, in the
  short form of `status-updates`. Finished work gives the checks
  run, with results,
  and the checks not run. Progress-only news, such as a passed
  rehearsal, goes only in your status file.
- While the user is away, your question can become a pick, as
  `~/.agents/skills/herdr-hub/references/away.md` says (read it by
  path, since a worker does not load `herdr-hub`). The
  hub sends you its recommended choice, marked as a pick the user can
  change later. Unpark that pull request, build on the choice,
  and mark it `orchestrator-proposed` in the plan's decisions, since the
  user did not decide it. When the user answers, the hub sends the
  answer. Mark it `user-decided`, and when it differs from the pick,
  change the plan and the pull request to match.
- Write each report, and wait on a long job you start yourself, as
  `~/.agents/skills/herdr-hub/references/worker-reports.md` says. For
  a report on several pull requests, run `hub report` in the worktree
  of the stack's last pull request, since its branch holds its
  parents' changes too. With several stacks, use the one the report
  names first. A job you send as build.md's section on
  script-checked jobs says needs no `hub wait`, since its model
  replies only after the job ends.
- Edit only your card through `card`, your plan notes, your item's
  roadmap page, your worktrees and branches, and your own files in
  the run folder.
- Every worker shares two files in the run folder, which the auto
  hub makes before workers start. Only append to them, with `>>`:
  `requests.sh`, the requests queued for the user, and
  `requests.log`, one line for each new request filed, which ship.sh
  writes.
- Check your context with `pde-context` at each milestone, as
  `ai/AGENTS.md`'s Context Size says. Past the handoff level it
  gives, write a handoff by `herdr-handoff`. It points to this file,
  your status file and each PR folder's `status.txt`, and copies none
  of their rules. Record it in your status file and report it to the
  hub instead of starting a session yourself.
- When the hub says your card is done or dropped, check that you
  hold nothing unsaved, then end your turn. Never close your own tab;
  the hub closes or parks it.
