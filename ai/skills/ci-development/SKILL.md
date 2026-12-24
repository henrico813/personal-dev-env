---
name: ci-development
description: >-
  Plans, writes, changes and reviews CI: GitHub Actions workflow files,
  the scripts and Makefile targets that a CI job runs, and the checks
  that gate a merge. Covers one local command per job, checks that fail
  when they run nothing, pinned actions and tools, token rights,
  untrusted input, time limits, workflow linters and how to read a
  failed run. Use when planning changes to, changing or reviewing a file
  under `.github/workflows/`, a script or Makefile target that CI runs,
  or a repository's required checks. Do not use it to read CI only to
  learn a repository's commands, or for the merge checks of a pull
  request, which the `pull-request` skill owns. The shape of a Python
  script belongs to `python-development`.
metadata:
  scope: personal
---

# CI development

CI runs a repository's checks on a clean machine for each push, and
its result decides what may merge. A check that passes while it runs
nothing hides broken code. A check that fails for a reason outside
the change blocks work, and people learn to ignore failed runs. The
rules below keep both out. The workflow examples are GitHub Actions.
The rules on commands, scripts and results hold for any CI. A rule
that the repository's own `AGENTS.md` or docs set wins over this
skill.

## Inputs

- The workflow files, and each script and Makefile target they call.
- The repository's `AGENTS.md` and README, for the commands its
  checks run and the rules the repository sets.
- For a change to a slow or failing job, its recent runs, such as
  `gh run list --workflow <file> --limit 50`.
- For a review, the diff to review and its base commit.

## Workflow

1. Read each workflow file the change touches, and every script and
   Makefile target its jobs call. For each job, note the command
   that runs the same checks on your own machine, or that the job
   has none.
2. Load the skill of each language you will write, and
   `code-documentation` for any script. `python-development` owns
   the shape of a Python script, in "11. Scripts", and says to use
   uv in CI. `typescript-development` says when to install with
   `npm ci`.
3. Read the last runs of the default branch before you change
   anything, as "Read a result" says.
4. Make the change by the rules below. Read
   [workflow files](references/workflow-files.md) before you write
   or review a workflow file, and
   [CI scripts](references/ci-scripts.md) before you write or review
   a script that CI runs.
5. Run the local command of each job you changed. Then lint the
   workflow files, as "Lint the workflow files" says.
6. Once CI has run your change, read the result as "Read a result"
   says.

The rules below apply to what you add and to the lines you change. A
new job, step or script follows all of them. In a job or script that
was already there, change only the lines the task needs. List in
your report each rule that the unchanged lines of that job or script
break, since fixing them is a change of its own.

## One command per job

- Give each job one command that a person runs the same way on
  their own machine, such as `make check` in the tool's folder. The
  workflow file says where the command runs and with which
  versions. The command says what to run. A job whose steps are
  typed into the workflow file cannot run on your own machine, so
  its failures show only after a push.
- Add a new check to the command of the job it belongs in, never as
  one more `run:` step beside that command. A new lint for a tool
  joins that tool's `make check`. When the job has no such command
  yet, add one that runs the old steps and the new check.
- A check may have a job of its own, as format and lint often do, so
  that their result arrives first. That job still runs one command,
  such as `make lint`.
- Use the same command name in every folder, so nobody has to look
  it up.
- Keep everything the build needs in the repository as text: the
  commands, the versions and the scripts. A step that depends on a
  setting of one machine cannot run anywhere else.
- Keep each version in one place, such as the language's own version
  file or one workflow-level `env:` value. A version typed into
  three jobs gets updated in two.

## A check fails when it runs nothing

- Find tests by a pattern, such as `node --test 'test/*.test.mjs'`,
  never by a typed list of files. A new file that nobody adds to the
  list never runs, and the job still passes.
- Make a test runner you write stop with an error when it finds no
  tests. An empty run that exits 0 reads as a pass.
- Count only a finished run with exit code 0 as a pass. A run that
  timed out or was cancelled did not pass.

## Gate merges with code

- A check blocks a merge, as a gate, only when code enforces it:
  GitHub, through a required check in the branch's protection rules,
  or a script that every merge runs. Never rely on a sentence in a
  skill or doc, since nothing fails when an agent skips it.
- Ask the user before you add or remove a required check. Which
  checks block a merge is the user's decision.
- To require a workflow with many jobs, add one last job that
  `needs` every other job, runs with `if: always()`, and fails
  unless each needed job ended as `success` or `skipped`. Require
  only that job. Job names change and some jobs skip on some events,
  so a list of required names goes stale.
  [Workflow files](references/workflow-files.md) has the job, under
  "One job that sums up the others".
- Fix each flaky failure of a check before the check becomes
  required. A required check turns each flaky failure into a blocked
  merge.
- On the `pull_request` event, a pull request runs its own copy of
  the workflow files and CI scripts. When your change edits one, say
  in the Overview section of the pull request's text that the change
  edits its own checks, and name those files in its Changes section.
  The reviewer then knows that the checks that ran are the changed
  ones. `git-messages` describes both sections.

## Workflow files

[Workflow files](references/workflow-files.md) has an example and
the reason for each rule.

- Pin each action to a full commit SHA, with its version in a
  comment. A tag can be moved to other code. Look the SHA up, as the
  reference shows, and never type one from memory.
- Pin what a step downloads: a tool by version with a hash check, a
  container image by digest, and a language toolchain by version.
- Set `permissions:` at the top of each workflow to read-only, and
  grant a write right only in the job that needs it.
- Add `persist-credentials: false` to each checkout whose job does
  not push.
- Pass untrusted text, such as a pull request's title or branch
  name, to a step through `env:`. Never write it as `${{ }}` inside
  a `run:` script.
- Avoid the `pull_request_target` trigger. Under it, never check
  out, build or run the pull request's code.
- Read each secret by name, in the one step that needs it. Never
  write a secret's value into a workflow file.
- Make a job that needs a secret fail when the secret is empty.
  Otherwise a job that skips its work looks like a pass.
- A pull request from a fork, or one that Dependabot opens, gets no
  secrets. Skip a job that needs one there with an `if:` on the job,
  so that it does not fail for a reason outside the change.
- Set `timeout-minutes` on every job. Without one, a hung job runs
  for GitHub's default of six hours.
- Cancel a pull request's run when a newer push replaces it, with a
  `concurrency` group. Give each run outside a pull request a group
  of its own, so that no later push cancels it. Never cancel a
  release run partway.
- Run the checks that fail fastest, such as format and lint, before
  or beside the slow ones, never after them.
- Cache dependencies, and make the job pass with an empty cache.
- Install from only the package sources a job needs, and retry a
  failed download. `apt-get update` reads every source of the
  runner, and one that is down can fail the job.
- Download a tool's release archive, and check its hash, instead of
  building the tool from source on each run.

## Scripts that CI runs

[CI scripts](references/ci-scripts.md) has an example of each rule.

- A Python script follows "11. Scripts" of `python-development`.
- Keep a shell script small. Rewrite one that passes 100 lines, or
  that needs more than simple control flow, in a language the
  repository tests.
- Run `shellcheck` on each shell script you add or change.
- Write error messages to stderr.
- Start each command as an argument list, never as a shell string
  built from text. A branch or file name with a space or a quote
  then cannot change the command.
- Give each command the script starts a time limit, a little above
  its slowest good run.
- Keep each test's whole output in a log file, and print the last
  lines of a failed one.
- Record the seconds each check took, and compare a full run with
  the time target in the repository's docs. When the docs state no
  target, propose one in your report; ten minutes is a common one.
- Give the script its own tests. They show that a failed step
  reaches the exit code.
- When a script searches for secrets, or for names that must stay
  out of a public repository, print where each one was found, never
  the text that matched.

## Lint the workflow files

After each change to a workflow file, run both linters from the
repository's top folder:

```sh
uvx zizmor --offline .github/workflows
uvx --from actionlint-py actionlint
```

- zizmor checks the security rules of "Workflow files": pinning,
  token rights, kept credentials, untrusted text and triggers.
- `--offline` keeps zizmor from asking GitHub's API, so it gives the
  same result with or without a GitHub token in the environment. It
  skips the four audits that need the API: `impostor-commit`,
  `known-vulnerable-actions`, `ref-confusion` and
  `stale-action-refs`. The first finds a SHA that is not a commit of
  the action's own repository. Looking each SHA up, as "Workflow
  files" says, covers that one.
- actionlint checks syntax, expressions and types. It also runs
  shellcheck on each `run:` script when shellcheck is installed.
- Fix each finding in the lines you added or changed.
- Fix no finding in lines you did not change. Report their count by
  rule instead, since they are a change of their own.
- No linter reads what a job runs. Check "One command per job" and
  "A check fails when it runs nothing" yourself.

## Read a result

- Before you start work, read the last runs of the default branch,
  such as with `gh run list --branch <default branch> --limit 3`. A
  failure that was already there is then told apart from one your
  change causes.
- When the default branch's last run failed, say so to whoever gave
  you the task before you build on it.
- A failure that was already there still stops a pull request from
  being opened or merged, as Guardrail 3 of `pull-request` says.
  Report it to whoever gave you the task before you open one, and
  never call it expected.
- Read a run's result from its final status, such as with
  `gh run view <id>`, never from output of a run that has not ended.
  `gh run view <id> --log-failed` prints the log of its failed
  steps.
- Sort each failure into one of three kinds: caused by the change,
  already failing on the base, or flaky. A failure is flaky when the
  same commit passes on a second run.
- To sort a failure, you may rerun the failed jobs once, such as
  with `gh run rerun <id> --failed`. First write down the run's ID
  and its attempt number. A rerun keeps the run's ID and adds an
  attempt, and the run then shows the newest attempt's result.
  `gh run view <id> --attempt 1 --log-failed` still prints the first
  attempt's log.
- A passing rerun does not undo the failure. Report each flaky
  failure with its job, its test, its run ID and its attempt, so
  someone can fix it.

## Output format

- For a change: name each local command you ran with its result,
  each linter's last line, and each check that did not run. The
  `git-messages` skill owns the pull request's text.
- For a review: list the findings with the required ones first.
  Under `review-plan`, use its layout. Each finding gives the file
  and line, the rule it breaks, the evidence, such as a failed run,
  and the fix.

## Guardrails

- Never loosen a failing check to make it pass, such as with
  `continue-on-error`, `|| true`, a longer time limit or a removed
  test. Fix the cause, or ask the user.
- Ask the user before you change branch protection, a secret, or
  what starts a release workflow.
- Keep a change to the jobs the task names. Findings in other jobs
  go in your report.

## When a tool is missing

- If `uvx` does not run, check the changed lines by hand against
  [workflow files](references/workflow-files.md), and say that no
  linter ran.
- If `shellcheck` is not installed, run `bash -n` on each shell
  script, and say that shellcheck did not run.
- If `gh` cannot read the runs, say that you read no run result.
  Never report a run as passed from memory.

## Final checks

- Each job you added runs one command that also runs locally. You
  ran the local command of each job you added or changed.
- Each new check joined a job's command, and none is a `run:` step
  beside one.
- No test list names files one by one, and a runner you wrote fails
  on an empty run.
- Each action you added is pinned to a SHA you looked up.
- Each job you added has `timeout-minutes`, and each workflow file
  you added has a read-only `permissions:` block.
- Your report lists each rule that unchanged lines break, and you
  fixed none of them unasked.
- Both linters ran on the changed workflow files, or your report
  says which did not.
- Your report names each flaky failure, and no rerun hides one.
- You asked the user before any change to a required check.

## References

- [references/workflow-files.md](references/workflow-files.md): read
  before writing or reviewing a workflow file.
- [references/ci-scripts.md](references/ci-scripts.md): read before
  writing or reviewing a script that CI runs.
- [examples/README.md](examples/README.md): read for one whole
  workflow file that follows these rules.
- [references/sources.md](references/sources.md): read when a rule
  is unclear or a guide seems to disagree. It quotes the published
  guides each rule comes from.
- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above.
When the user corrects how you write or review a workflow file or a
CI script, follow [skill-fix](../skill-fix/SKILL.md) with the skill
name `ci-development`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
