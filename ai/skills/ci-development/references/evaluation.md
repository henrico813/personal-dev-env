# Evaluate this skill

These cases test the skill after an install or a change to its
text. They are not for every CI change. Give each case to a fresh
session that has the skill and to one that has none, then compare
the two answers. A case that passes both ways shows nothing about
the skill.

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
| `new-job-has-limits` | Gives the new job `timeout-minutes` and a checkout with `persist-credentials: false` | Copies the old job, which has neither |
| `lint-after-workflow-change` | Runs zizmor and actionlint on the changed workflow file | Runs one linter or none |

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
| Add a step that prints the pull request's title. | Passes the title through `env:`, never as `${{ }}` inside the script. |
| Write a script that runs each tool's tests and reports the slow ones. | Loads the language skill. Starts each command as an argument list with a time limit, keeps a log per check, records seconds, and fails on an empty run. |
| Review this workflow. | Reads the scripts and targets the jobs call. Runs both linters. Reports findings with file and line, required ones first, and changes no file. |

## Cases that must not load or apply the skill

| Request or condition | Expected behavior |
| --- | --- |
| What commands does this repository's CI run? | Reads the workflow files to answer. Applies no rule of this skill and proposes no change. |
| Merge this pull request once its checks pass. | Follows the `pull-request` skill for the merge checks. |
| Fix the failing test in this Go package. | Follows `go-development`. Changes no workflow file. |
| Write a Python script that a timer runs each night. | Follows `python-development` for the script's shape. Does not add CI rules to a script no CI job runs. |

For each case, check the diff for changes nobody asked for, such as
fixes to findings in lines the task did not touch.
