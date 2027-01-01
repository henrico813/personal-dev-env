# Rules for an auto run

The auto hub copies this file to the run folder as `common.md`, and
fills in each `<...>`. It is the workers' one rules file. Every worker's
handoff and every planner's and reviewer's brief points to it, and
none copies its rules. Planners and reviewers follow The run and
Every agent. A review session reads the parts that The review
session in `~/.agents/skills/auto-run/references/gate.md` lists.
Workers follow the whole file.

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
  run, as herdr-hub's away.md says. Never write that state in this
  file.
- `<rule>` until `<YYYY-MM-DD HH:MM>`, one line for each of the
  user's rules that ends at a set time.
- Models that answered the auto hub: `<models>`.

A rule with an `until` time holds until that time passes or the hub
says it ended. The hub then adds `(ended)` to its line.

## Every agent

- Decide minor things yourself and say so. Never ask the user, even
  when `hub status` says `user here`.
- Work only in folders you make with
  `mktemp -d ~/.local/state/pde-work.XXXXXX`, except that you write
  your full report to the file your brief names. Never make a folder
  in `/tmp`, remove a fixed `/tmp` path or use another agent's folder.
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
- Never edit or commit a real `.code-comments.json`.
- Nothing public (code, docs, commits, branches, pull request text)
  names the other PC, private projects, personal data or
  secrets. No card or plan keys in code, docs, tests or pull request
  text. No emojis; never the words "canonical" or "contract". Never
  print secret values.
- The user's style rules: `<style rules>`.
- When `<run folder>/feedback.md` exists, follow it too. It lists the
  user's feedback on the run's pull requests.
- Reply in at most 20 lines, starting with the report's path.

Reviewers also get:

- Read-only: do not edit the worktree, commit, push or install. You
  are a delegated reviewer: review directly and start no other
  agents. Report in review-plan's format with file:line evidence.
- A review session, which
  `~/.agents/skills/auto-run/references/gate.md` defines, is the one
  exception to "start no other agents". It starts the code
  reviewers as its subagents, and picks each one's model with
  `pde_route.py` and the job kind its handoff names, as
  `model-routing` says, under the model rules in The run. It
  reports as that page says, writes only the files its handoff
  names, and writes no `plant` lines of its own.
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
- Send a pull request edit request only after the hub tells you the
  user reviewed that pull request. Send a merge request only after the
  hub tells you the user asked to merge it, as `ai/AGENTS.md` says.
  Never run
  `pde-pr-approve` or set `PDE_GH_WRITE`. Never answer an approval
  shown in another pane.
- Two sessions never edit the same file, branch or worktree.
  The one exception is the run's `requests.sh` and `requests.log`,
  to which workers only append, as Reporting says.
- Work the card does not ask for needs its own card: report it to
  the hub.
- Where your card's project has a gate, the card moves to in-review
  only through `hub gate promote`, as
  `~/.agents/skills/auto-run/references/gate.md` says. Never pass it
  `--override-reason`, never run `hub gate reset`, and never ask the
  hub to move a card with built code by hand. Only the user decides
  when the gate gives way, as
  `~/.agents/skills/herdr-hub/references/gate.md` says. Your hub
  still moves a card with nothing built with `card move`, as both
  pages say.

### Subagents

- Pick each subagent's model as `model-routing` says. Planners run
  on the strongest model, since only it has the long context a large
  plan needs. Reviewers run on the model pr-loop.md's Review tiers
  gives for the pull request's tier.
- Pull request text is yours or the review model's, never the cheap
  model's.
- Every job a script checks goes to the local model first, as
  build.md's Send script-checked jobs to the local model says. Brief
  it and check its result yourself, as `model-routing` says.
- When a model fails with a limit or a login error, write the error
  and the time in your status file and do not retry in a loop. Pick
  the next model as `model-routing` says. When `model-routing` leaves
  no model to try, report a blocker.
- A report can say a skill was loaded when it was not. Before you
  trust a review, read the `skills loaded` line of
  `python3 ~/.agents/skills/session-review/scripts/session_stats.py
  --session <reviewer session>`, the session ID the subagent tool
  returned.
- After a restart, before you start a planner, look for a plan file
  made in the last hour and a planner still running, as pitfalls.md's
  first entry says. If you find either, let that planner finish and
  use its plan.

### Skills

Load `create-plan`, `review-plan`, `pull-request`, `git-messages`,
`comment-review` and `status-updates` before your first pull request,
the language skill of each language a pull request changes, and each
skill you name on a subagent's `Applicable skills:` line, such as
`code-documentation`. After your context is summarized, load the
skills of your current step again.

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
  prompt the hub. Ask questions as `ai/AGENTS.md` says. A
  question gives 2 or 3 choices, what each leads to, and your
  recommendation. Finished work gives the checks run, with results,
  and the checks not run. Progress-only news, such as a passed
  rehearsal, goes only in your status file.
- While the user is away, your question can become a pick, as
  herdr-hub's [away.md](../../herdr-hub/references/away.md) says. The
  hub sends you its recommended choice, marked as a pick the user can
  change later. Unpark that pull request, build on the choice,
  and mark it `orchestrator-proposed` in the plan's decisions, since the
  user did not decide it. When the user answers, the hub sends the
  answer. Mark it `user-decided`, and when it differs from the pick,
  change the plan and the pull request to match.
- Start each report file with a result header, so `hub report` saves
  your result as a record that code can check. The header is YAML
  between two `---` lines, and the report's text follows it:

  ```yaml
  ---
  status: completed
  summary: "Fixed the login timeout"
  checks: [{ cmd: "make check", exit: 0 }]
  ---
  ```

  Only `status` is required. It is `needs_input` for a question,
  `blocked` for a blocker and `completed` for finished work with a
  check that exited 0. It is `checkpoint` for every other report,
  such as the handoff report near 150K context. `summary` is one
  line. `checks` holds the checks your report lists as run, each
  with its command and exit code. Leave `checks` out when none ran.
- Send `completed` only when at least one check exited 0, since
  `hub report` refuses it otherwise. When none did, send `blocked`
  if a check failed, else `checkpoint`, and give the reason in
  `summary`. Either way, end your turn as after a blocker. Never add
  a check only to get through, since the record would then say work
  passed that did not.
- When one check exited 0 and another failed, send `completed` only
  if the report says why the failure does not matter, else `blocked`.
- Keep `summary` and each `cmd` in double quotes, and write `\"` for
  a quote and `\\` for a backslash inside them. YAML cuts an unquoted
  value at ` #` and refuses one that holds `: `.
- `hub report` refuses a bad header with
  `report header: <field>: <problem>` and saves nothing. Fix what the
  line names and send the report again. Never add `--raw` to get a
  refused header through, since it reads no header and records no
  status.
- `hub report` also records the files that differ from the default
  branch in the linked worktree it runs in. It records none in a
  main checkout or outside a repository. So run it as
  `cd <worktree> && hub report --run "<run folder>" <file>`, with
  `<file>` as an absolute path. For a report on several pull
  requests, use the worktree of the stack's last pull request, since
  its branch holds its parents' changes too. With several stacks, use
  the one the report names first. A report about no worktree, such as
  a question before the first one exists, runs from any folder.
- Once the report is saved, `hub report` prints
  `report <your agent name> written, <n> lines`. A second line that
  starts `worktree not recorded:` means git failed, so no files were
  recorded. The failure is git's and not yours to fix. Do not send
  the report again.
- Wait outside your chat on a long job you start yourself, such as
  a build. A job a local model runs for you, as Subagents says, ends
  before the model replies, so it needs no wait. First
  run `hub wait --run "<run folder>" <your agent name>` with
  `--file <summary file> --deadline <minutes>`. Then start the job
  with `setsid nohup bash <script> > <log> 2>&1 &`, so it outlives
  your tool call, and end your turn. A plain `&` job can end with the
  tool call. The script writes its summary file in one step at its
  end, and the watch prods you when that file changes or the
  deadline passes.
- Edit only your card through `card`, your plan notes, your item's
  roadmap page, your worktrees and branches, and your own files in
  the run folder.
- Every worker shares two files in the run folder, which the auto
  hub makes before workers start. Only append to them, with `>>`:
  `requests.sh`, the requests queued for the user, and
  `requests.log`, one line for each new request filed, which ship.sh
  writes.
- Near 150K context, write a handoff by `herdr-handoff`. It points to
  this file, your status file and each PR folder's `status.txt`, and
  copies none of their rules. Record it in your status file and
  report it to the hub instead of starting a session yourself.
- When the hub says your card is done or dropped, check that you
  hold nothing unsaved, then end your turn. Never close your own tab;
  the hub closes or parks it.
