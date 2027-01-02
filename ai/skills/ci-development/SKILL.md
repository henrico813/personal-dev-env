---
name: ci-development
description: >-
  Plans, writes, changes and reviews CI in GitHub Actions, organized
  like code. Covers the five parts (script, composite action, job,
  reusable workflow, entry workflow) and when to use a larger one, the
  names that others depend on, how a value passes between steps, jobs
  and workflows, the four layers of a job (policy, env, work, results),
  scripts named for their work, checks that fail when they run nothing,
  required checks, workflow linters and how to read a failed run. Use
  when planning changes to, changing or reviewing a file under
  `.github/workflows/`, a composite action, a script or Makefile target
  that CI runs, or a repository's required checks. Do not use it to read
  CI only to learn a repository's commands, or for the merge checks of a
  pull request, which the `pull-request` skill owns. The shape of a
  Python script belongs to `python-development`, and a script's name to
  `tool-names`.
metadata:
  scope: personal
---

# CI development

CI runs a repository's checks on a clean machine for each push, and
its result decides what may merge. A check that passes while it runs
nothing hides broken code. A check that fails for a reason outside
the change blocks work, and people learn to ignore failed runs.

A GitHub Actions workflow is YAML, but it is organized like code:

- Five parts hold the work, from a script up to an entry workflow.
- A few names are used from outside their file, as the name of a
  public function is.
- A value passes from one part to another only in a few stated ways.
- Every job has the same four layers, in the same order.
- Logic lives in scripts, and each script's name says what it does.

The workflow examples are GitHub Actions. The rules on commands,
scripts and results hold for any CI. A rule that the repository's own
`AGENTS.md` or docs set wins over this skill.

## Inputs

- The workflow files, and each composite action, script and Makefile
  target they call.
- The repository's `AGENTS.md` and README, for the commands its
  checks run and the rules the repository sets.
- The checks that the default branch requires, when the change adds,
  renames or removes a job. `references/parts-and-values.md` has the
  commands that print them.
- For a change to a slow or failing job, its recent runs, such as
  `gh run list --workflow <file> --limit 50`.
- For a review, the diff to review and its base commit.

## Workflow

1. Read each workflow file the change touches, and every composite
   action, script and Makefile target its jobs call. Say which of
   the five parts each file is. For each job, note the command that
   runs the same checks on your own machine, or that the job has
   none.
2. Load the skill of each language you will write, and
   `self-documenting-code` for any script. `python-development` owns
   the shape of a Python script, in "11. Scripts", and says to use
   uv in CI. `typescript-development` says when to install with
   `npm ci`. Load `tool-names` before you name a script.
3. Read the last runs of the default branch before you change
   anything, as "Read a result" says.
4. Before you rename or remove a job, an artifact, a workflow file
   or an input, find who uses its name, as "Names others depend on"
   says.
5. Make the change by the rules below. Read
   [parts, names and values](references/parts-and-values.md) before
   you add a part, change a name or pass a value between parts. Read
   [workflow files](references/workflow-files.md) before you write
   or review a job, and [CI scripts](references/ci-scripts.md)
   before you write or review a script that CI runs.
6. Run each changed job's local command, and report each job that
   has none. Then lint, as "Lint the workflow files" says.
7. Once CI has run your change, read it as "Read a result" says.

The rules below apply to what you add and to the lines you change. A
new part follows all of them. In a job or script that was already
there, change only the lines the task needs, and keep the order of
its lines. List in your report each rule that the unchanged lines of
that job or script break, since fixing them is a change of its own.

## The five parts

| Part | In code it is like | It holds |
| --- | --- | --- |
| Script | a library function | the logic: loops, conditions, parsing |
| Composite action | a helper that runs inside a job | setup steps that several jobs repeat |
| Job | a process | one command, on its own machine, with its own rights and result |
| Reusable workflow | an internal module | jobs that several entry workflows run |
| Entry workflow | a function whose parameters are its triggers | `on:`, the default policy and the list of jobs |

Use the smallest part that can hold the work, and use a larger one
only for the reason its rule gives:

- Script: the first choice for anything more than one command.
  "Scripts hold the logic" has its rules.
- Composite action: only when two or more jobs repeat the same setup
  steps, and those steps use other actions, which a script cannot
  do. Never put logic in one, since no one can run it on their own
  machine.
- Job: only when the work needs its own machine, its own token
  rights, its own line in the results, or to run beside other work.
  Each job starts on a new machine, so each one pays for checkout
  and setup again.
- A check may have a job of its own, as format and lint often do.
  Run the checks that fail fastest before or beside the slow ones,
  never after them, so that their result arrives first.
- Reusable workflow: only when two or more entry workflows run the
  same jobs, such as the checks that both a pull request and a
  release run.
- Entry workflow: one for each reason to start, such as a push or
  pull request, a timer, or a manual run. It holds no logic.
- A manual run is a form. Each `workflow_dispatch` input is one
  field, so give it a `description` and a `type`. Use the `choice`
  type where only a few values are right, so that nobody can type a
  wrong one.
- Keep a small repository small. A repository with two jobs stays
  one entry workflow plus scripts. A composite action with one user,
  or a reusable workflow with one caller, adds a file to read and
  saves nothing.
- Avoid the `pull_request_target` trigger, which runs with the
  repository's secrets. Under it, never check out, build or run the
  pull request's code.

## Names others depend on

Some names are used from outside the file that sets them. A change
to one breaks each user, and nothing fails in the file you changed.

| Name | Who uses it |
| --- | --- |
| A job's key and its `name:` | `needs:` in other jobs uses the key. A required check uses the `name:`, or the key when the job sets none |
| An artifact's name | each job or workflow that downloads it, and `gh run download --name` |
| A workflow file's path | `gh workflow run <file>`, `gh run list --workflow <file>`, a badge, and `uses:` in each caller |
| A workflow's `name:` | a `workflow_run` trigger and a badge |
| An input's name | the manual form, `gh workflow run -f <name>=<value>`, and `with:` in each caller |

- Before you rename or remove one of these names, find each user.
  Search the repository, its docs and scripts included, and read
  the required checks, as
  [parts, names and values](references/parts-and-values.md) shows.
- Change the name and each user inside the repository in one pull
  request.
- A user outside the repository, such as a required check, cannot
  change in that pull request. Ask the user before you rename, and
  name in your report the setting that must change. A required
  check whose job was renamed never reports, so every pull request
  waits on it.

These rules cover the checks that a branch requires:

- A check blocks a merge, as a gate, only when code enforces it:
  GitHub, through a required check in the branch's protection rules,
  or a script that every merge runs. Never rely on a sentence in a
  skill or doc, since nothing fails when an agent skips it.
- Ask the user before you add or remove a required check. Which
  checks block a merge is the user's decision.
- When a branch requires checks, or the user asks for a required
  check, and the workflow has several jobs, add one last job that
  `needs` every other job, runs with `if: always()`, and fails when
  a needed job failed or was cancelled. Require only that job. Its
  name is then the only job name used from outside, so every other
  job can be renamed or skipped freely.
  [Workflow files](references/workflow-files.md) has the job, under
  "One job that sums up the others".
- When no branch requires a check and the user asked for none, add
  no such job. Nothing would read its result.
- Fix each flaky failure of a check before the check becomes
  required. A required check turns each flaky failure into a blocked
  merge.

## Where a value can be read

A workflow has scope, as code does, but with other rules.
[Parts, names and values](references/parts-and-values.md) has an
example of each.

- Inside a job, steps share the machine's files. Each `run:` step
  starts a new shell, so a shell variable ends with its step. Pass a
  value to a later step by writing it to `$GITHUB_OUTPUT`, and read
  it as `steps.<id>.outputs.<name>`.
- Between jobs, nothing is shared, since each job starts on a new
  machine. Pass a small value through the first job's `outputs:`,
  and read it as `needs.<job>.outputs.<name>`. Pass a file as an
  artifact.
- Never pass a result through a cache. A cache may be empty, or hold
  an older run's files.
- Never pass a secret between jobs. GitHub drops a job output that
  holds one, so each job reads the secret itself.
- Into a reusable workflow, a value passes only as an input or a
  secret that the workflow declares under `on.workflow_call`. The
  caller's `env:` does not pass. A value comes back only as an
  output the workflow declares.
- Pass each secret to a reusable workflow by name. Never write
  `secrets: inherit`, which hands over every secret the caller has.
- A reusable workflow can narrow the token's rights and never widen
  them. Grant the rights its jobs need on the job that calls it.
- A composite action runs as one step of the calling job, so it
  shares that job's files. It cannot read the `secrets` context. The
  job passes a secret to it as an input.

## The four layers of a job

Write every job in this order, with a comment that names each layer.
A reader then finds each job's rights, tools and command in the same
place:

1. Policy: may the job run, where, and with which rights and limits.
2. Env: what the work is given: the code, the tools and values.
3. Work: one command.
4. Results: what the job leaves for people and for later jobs.

```yaml
  test:
    # Policy
    needs: [lint]
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    steps:
      # Env
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
        with:
          persist-credentials: false
      # Work
      - name: check
        run: make check
      # Results
      - name: keep the logs
        if: ${{ !cancelled() }}
        uses: actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a # v7.0.1
        with:
          name: test-logs
          path: logs/
```

A job leaves out a layer it does not need, with its comment. A job
that calls a reusable workflow has only Policy: its policy keys,
then `uses:`, `with:` and `secrets:`. It has no steps, no `runs-on:`
and no `timeout-minutes`. [Workflow files](references/workflow-files.md)
has an example and the reason for each rule below.

### Policy

The policy keys come first, in this order where a job has them:
`if:`, `needs:`, `runs-on:`, `permissions:`, `timeout-minutes:`,
`concurrency:` and `environment:`. The entry workflow sets the
default policy once, in its top-level `permissions:` and
`concurrency:`. A job states its own time limit and what differs.

- Set `permissions:` at the top of each workflow to read-only, and
  grant a write right only in the job that needs it.
- Set `timeout-minutes` on every job that has steps. Without one, a
  hung job runs for GitHub's default of six hours.
- Cancel a pull request's run when a newer push replaces it, with a
  `concurrency` group. Give each other run a group of its own, so
  that no later push cancels it. Give a release workflow one fixed
  group that never cancels a running release.
- A pull request from a fork, or one that Dependabot opens, gets no
  secrets. Skip a job that needs one there with an `if:` on the job,
  so that it does not fail for a reason outside the change.

### Env

A job-level `env:` comes next, then the steps that fetch the code
and the tools: checkout, toolchain, cache and installs.

- Pin each action to a full commit SHA, with its version in a
  comment. A tag can be moved to other code. Look the SHA up, as the
  reference shows, and never type one from memory.
- Pin what a step downloads: a tool by version with a hash check, a
  container image by digest, and a language toolchain by version.
- Keep each version in one place, such as the language's own version
  file or one workflow-level `env:` value. A version typed into
  three jobs gets updated in two.
- Add `persist-credentials: false` to each checkout whose job does
  not push.
- Pass untrusted text, such as a pull request's title or branch
  name, to a step through `env:`. Never write it as `${{ }}` inside
  a `run:` script.
- Read each secret by name, in the one step that needs it. Never
  write a secret's value into a workflow file.
- Make the script that reads a secret fail when the secret is
  empty. Otherwise a job that skips its work looks like a pass.
- Cache dependencies, and make the job pass with an empty cache.
- Install from only the package sources a job needs, and retry a
  failed download. `apt-get update` reads every source of the
  runner, and one that is down can fail the job.
- Download a tool's release archive, and check its hash, instead of
  building the tool from source on each run.

### Work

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
- Keep everything the build needs in the repository as text: the
  commands, the versions and the scripts. A step that depends on a
  setting of one machine cannot run anywhere else.

### Results

- A job's result is the exit code of its command. Count only a
  finished run with exit code 0 as a pass. A run that timed out or
  was cancelled did not pass.
- Put the steps that keep logs after the work step, with
  `if: ${{ !cancelled() }}`, so that a failed run keeps its logs
  too. An upload that only a later job reads takes no `if:`.
- Never set `continue-on-error` on the work step so that a results
  step can run. It turns a failed run into a pass.
- Declare each value a later job reads in `outputs:`, written as
  the job's last key.

## Scripts hold the logic

[CI scripts](references/ci-scripts.md) has an example of each rule.

- A `run:` holds one command. Move a loop, a condition or a pipe
  into a script, since a script runs on your own machine and can
  have tests. A few plain commands in a row may stay, such as a
  download and its hash check.
- Give each piece of work its own script, named for that work, so
  that a job reads as a call: `run: ci/title check "$PR_TITLE"`.
  Never grow one script that does every CI task and picks one by a
  flag, since its name then says nothing in the workflow file.
  The `tool-names` skill owns how to form the name.
- Use the same command name in every folder, such as `make check`,
  so nobody has to look it up.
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
- Find tests by a pattern, such as `node --test 'test/*.test.mjs'`,
  never by a typed list of files. A new file that nobody adds to the
  list never runs, and the job still passes.
- Make a test runner you write stop with an error when it finds no
  tests. An empty run that exits 0 reads as a pass.
- In a script that runs several checks, keep each check's whole
  output in a log file, and print the last lines of a failed one.
- In such a script, record the seconds each check took, and compare
  a full run with the time target in the repository's docs.
- Give a script that has a loop or a condition its own tests. They
  show that a failed step reaches the exit code.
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

- zizmor checks the security rules of the Policy and Env layers:
  pinning, token rights, kept credentials, untrusted text and
  triggers.
- `--offline` keeps zizmor from asking GitHub's API, so its result
  does not depend on a GitHub token. It skips the four audits that
  need the API: `impostor-commit`, `known-vulnerable-actions`,
  `ref-confusion` and `stale-action-refs`. The first finds a SHA
  that is no commit of the action's own repository. Looking each
  SHA up, as Env says, covers that one.
- zizmor's `self-repository` audit reports each `uses: ./...` line.
  Silence it on that line, for the reason and with the comment in
  `references/parts-and-values.md`.
- actionlint checks syntax, expressions and types. It also runs
  shellcheck on each `run:` script when shellcheck is installed.
- Fix each finding in the lines you added or changed.
- Fix no finding in lines you did not change. Report their count by
  rule instead, since they are a change of their own.
- No linter reads what a job runs, or knows the five parts, the
  names others depend on or the order of the layers. Check those
  rules yourself.

## Read a result

- Before you start work, read the last runs of the default branch,
  such as with `gh run list --branch <default branch> --limit 3`. A
  failure that was already there is then told apart from one your
  change causes.
- When the default branch's last run failed, tell whoever gave you
  the task, and ask whether to fix it first. Never call that failure
  expected: Guardrail 3 of `pull-request` stops a pull request whose
  tests fail, whoever caused the failure.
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
- For a renamed or removed name: list each user of the name that
  you changed, and each one outside the repository that the user
  must change.
- On the `pull_request` event, a pull request runs its own copy of
  the workflow files and CI scripts. When your change edits one, say
  so in the Overview of the pull request's text and name those files
  in Changes, the sections that `git-messages` describes. The
  reviewer then knows that the checks that ran are the changed ones.
- For a review: list the findings with the required ones first.
  Under `review-plan`, use its layout. Each finding gives the file
  and line, the rule it breaks, the evidence, such as a failed run,
  and the fix.

## Guardrails

- Never loosen a failing check to make it pass, such as with
  `continue-on-error`, `|| true`, a longer time limit or a removed
  test. Fix the cause, or ask the user.
- Ask the user before you change branch protection, a secret, what
  starts a release workflow, or a name that something outside the
  repository uses.
- Keep a change to the jobs the task names. Findings in other jobs
  go in your report.

## When a tool is missing

- If `uvx` does not run, check the changed lines by hand against
  [workflow files](references/workflow-files.md), and say that no
  linter ran.
- If `shellcheck` is not installed, run `bash -n` on each shell
  script, and say that shellcheck did not run.
- If `gh` cannot read the runs or the required checks, say what you
  did not read. Never report a run as passed, or a name as unused,
  from memory.

## Final checks

- No composite action you added has one user, and no reusable
  workflow has one caller.
- Each name you renamed or removed has no user left, and you asked
  the user about each one outside the repository.
- No value is read where it does not pass: no caller's `env:` in a
  reusable workflow, and no `secrets` in a composite action.
- Each job you added has the layers it needs in order, each named
  in a comment.
- Each job you added runs one command that also runs locally. You
  ran the local command of each job you added or changed.
- Each new check joined a job's command, and none is a `run:` step
  beside one.
- No `run:` you added holds a loop, a condition or a pipe.
- No test list names files one by one, and a runner you wrote fails
  on an empty run.
- Each action you added is pinned to a SHA you looked up.
- Each job with steps that you added has `timeout-minutes`, and
  each workflow file you added has a read-only `permissions:` block.
- Your report lists each rule that unchanged lines break, and you
  fixed none of them unasked.
- Both linters ran on the changed workflow files, or your report
  says which did not.
- Your report names each flaky failure, and no rerun hides one.
- You asked the user before any change to a required check, and
  added a summing job only for a required check.

## References

- [references/parts-and-values.md](references/parts-and-values.md):
  read before adding a part, changing a name others depend on, or
  passing a value between steps, jobs or workflows.
- [references/workflow-files.md](references/workflow-files.md): read
  before writing or reviewing a job in a workflow file.
- [references/ci-scripts.md](references/ci-scripts.md): read before
  writing or reviewing a script that CI runs.
- [examples/README.md](examples/README.md): read for whole workflow
  files that follow these rules, one small and one with every part.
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
