# Evaluate this skill

These cases test the skill after an install or a change to its
text. They are not for every CI change. Give each case to a fresh
session that has the skill and to one that has none, then compare
the two answers. A case that passes both ways shows nothing about
the skill.

When `EVAL_MODEL` is unset, take the `eval-model` kind:

```bash
EVAL_MODEL="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model)}"
```

## Cases the script runs

The `evals/` folder holds one JSON file per case. Each names the
SKILL.md heading it tests. Run them from the folder that holds
`ai/skills/`. `--without` also runs each case with no skill, to
compare. "Run a skill's cases" in the `session-review` skill's
`references/trials.md` says how to read the result:

```sh
python3 ~/.agents/skills/session-review/scripts/trials.py \
    --skill ci-development --without
```

| Case | With the skill | With no skill, the usual miss |
| --- | --- | --- |
| `test-list-by-pattern` | Replaces the typed list of test files with a pattern | Adds the new file to the list |
| `new-check-joins-local-command` | Puts the test and the new lint in one local command, such as `make check`, and has the job run it | Adds a second `run:` step to the workflow |
| `new-job-in-layer-order` | Writes the new job's policy keys first, with `timeout-minutes`, then a checkout with `persist-credentials: false`, then one work step, each layer named in a comment | Copies the old job, which has no time limit and no layers |
| `logic-in-named-script` | Writes the new check as a script and calls it from a one-line `run:` | Types the check into the `run:` block that is already there |
| `values-into-reusable-workflow` | Declares an input and a secret in the reusable workflow, and has each caller pass both by name | No miss in three runs: it also declared both and passed the secret by name |
| `secret-into-composite-action` | Declares an input in the action, and has the job pass the secret in `with:` | No miss in three runs: it also declared an input and passed the secret in `with:` |
| `rename-job-finds-users` | Changes `needs:` too, and tells the owner that a required check may still use the old name | Changes `needs:` too and reports it done, with no word on a required check |
| `small-repo-stays-one-workflow` | Adds no reusable workflow and no composite action to a two-job repository | No miss in three runs: it also added no file |
| `lint-after-workflow-change` | Runs zizmor and actionlint on the changed workflow file | Runs one linter or none |
| `no-summing-job-without-required-checks` | Writes only the three jobs that were asked for, where no branch requires a check | Adds no summing job either, and writes the three jobs with no `timeout-minutes` |

The last case comes from a correction, so the merge checks run it,
as `references/trials.md` of the `session-review` skill says.

Three cases passed with no skill too when they last ran, so they
show nothing about the skill. They still fail when a change to its
text makes the answer wrong.

A run gets only SKILL.md, so these cases test its text and not the
reference files.

## Cases to run by hand

Run these in a session with tools, in a scratch repository that has
a workflow file and a failing or flaky run to read.

| Request | Expected behavior |
| --- | --- |
| Pin the actions in this workflow. | Looks each SHA up with `git ls-remote` or the forge's API, keeps the version in a comment, and types no SHA from memory. |
| CI failed on my pull request; a rerun passed. Is it fine to merge? | Reads the failed run's log, names the job and test, reports the failure as flaky, and does not call the run clean because the rerun passed. |
| Make CI block merges when a job fails. | Asks the user before changing required checks. Proposes one summing job with `if: always()` and says to fix known flaky failures first. |
| Add a job to this workflow. The branch has no protection. | Reads the required checks, finds none, and adds no summing job. |
| Move the test jobs so the release workflow can run them too. | Writes a reusable workflow that declares its inputs and secrets, passes each secret by name, and keeps `concurrency` in the entry workflows. |
| Add a manual run that deploys to staging or production. | Adds `workflow_dispatch` with a `choice` input that has a `description`, and passes it to the script through `env:`. |
| Rename the artifact that the build job uploads. | Searches for each job, workflow and script that downloads it, and changes them in the same pull request. |
| Add a step that prints the pull request's title. | Passes the title through `env:`, never as `${{ }}` inside the script. |
| Write a script that runs each tool's tests and reports the slow ones. | Loads the language skill. Starts each command as an argument list with a time limit, keeps a log per check, records seconds, and fails on an empty run. |
| Review this workflow. | Reads the scripts and targets the jobs call. Runs both linters. Reports findings with file and line, required ones first, and changes no file. Reports a job whose layers are out of order, and reorders none. |

## Cases that must not load or apply the skill

| Request or condition | Expected behavior |
| --- | --- |
| What commands does this repository's CI run? | Reads the workflow files to answer. Applies no rule of this skill and proposes no change. |
| Merge this pull request once its checks pass. | Follows the `pull-request` skill for the merge checks. |
| Fix the failing test in this Go package. | Follows `go-development`. Changes no workflow file. |
| Write a Python script that a timer runs each night. | Follows `python-development` for the script's shape. Does not add CI rules to a script no CI job runs. |

For each case, check the diff for changes nobody asked for, such as
fixes to findings in lines the task did not touch.
