# Parts, names and values

Read this before you add a part, change a name that others depend
on, or pass a value between steps, jobs or workflows. Each section
gives rules of "The five parts", "Names others depend on" or "Where
a value can be read" in [SKILL.md](../SKILL.md), with an example.
[The larger example](../examples/README.md) shows every part in one
repository. [Sources](sources.md) quotes GitHub's docs for each fact
about what passes and what does not.

## Contents

- Where each part lives
- Refer to a part of the same repository
- A composite action
- A reusable workflow
- An entry workflow with a manual form
- Find who uses a name
- Rename a name
- A value inside a job
- A value between jobs
- A value into a reusable workflow
- A secret into a composite action

## Where each part lives

| Part | File | Started by |
| --- | --- | --- |
| Script | a folder for CI scripts, such as `ci/`, or a Makefile target | a `run:` line, or a person |
| Composite action | `.github/actions/<name>/action.yml` | a step's `uses: ./.github/actions/<name>` |
| Job | a key under `jobs:` in a workflow file | its workflow |
| Reusable workflow | `.github/workflows/<file>.yml`, with `on: workflow_call` | a job's `uses: ./.github/workflows/<file>.yml` |
| Entry workflow | `.github/workflows/<file>.yml`, with any other trigger | GitHub, on the events under `on:` |

GitHub reads workflow files only from `.github/workflows/` itself,
never from a folder inside it. So a reusable workflow sits beside
the entry workflows, and only its `on: workflow_call` tells the two
apart. Say which it is in the file's first comment.

## Refer to a part of the same repository

Write the path of a reusable workflow or a composite action of the
same repository with `./` in front, and add zizmor's comment:

```yaml
uses: ./.github/workflows/checks.yml # zizmor: ignore[self-repository]
```

GitHub also reads a newer form, `$/.github/workflows/checks.yml`.
Its docs recommend that form for an action, since it needs no
checkout, and say that GitHub Enterprise Server does not have it.
The two linters disagree on it:

- actionlint reads only the `./` form. With it, actionlint also
  checks each `with:` and `secrets:` of a caller against what the
  called workflow declares, so a mistyped input name fails the lint.
- zizmor's `self-repository` audit asks for the `$/` form. The `./`
  form reads the runner's files, which an earlier step can change,
  and GitHub does not count it as pinned. The comment turns that one
  audit off for the line.

So the `./` form is the weaker of the two, and this skill takes it
only because a lint that fails on every `$/` line gets turned off.
Run `uvx --from actionlint-py actionlint` on a file with a `$/` path
to see whether this still holds. Once actionlint accepts `$/`, use
it and drop the comment.

The `./` form of a composite action reads the action from the
checked-out files, so the job's checkout comes before the step that
uses it.

## A composite action

A composite action holds setup steps that two or more jobs repeat.
It can call other actions, which a script cannot do:

```yaml
# .github/actions/setup/action.yml
name: Set up Node
description: Install Node and the packages from the lockfile.
runs:
  using: composite
  steps:
    - uses: actions/setup-node@8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce # v7.2.0
      with:
        node-version-file: .node-version
        cache: npm
    - name: install the packages
      shell: bash
      run: npm ci
```

- Each `run:` step in a composite action needs a `shell:`. A job's
  `run:` step has a default shell, and a composite action has none.
- The log shows a composite action as one step. Keep it to setup, so
  that a failed check never hides inside it.
- When only one job would use it, write the steps in that job.

## A reusable workflow

A reusable workflow holds jobs that two or more entry workflows run.
It declares each value it takes and each value it gives back:

```yaml
# .github/workflows/checks.yml
# A reusable workflow: the checks that CI and a release both run.
on:
  workflow_call:
    inputs:
      slow-tests:
        description: Also run the tests that take minutes.
        type: boolean
        default: false
    secrets:
      registry-token:
        description: Reads the private packages.
        required: true
    outputs:
      version:
        description: The version the build job read from the package.
        value: ${{ jobs.build.outputs.version }}
```

A caller is a job with `uses:` and no steps:

```yaml
  checks:
    # Policy
    permissions:
      contents: read
    uses: ./.github/workflows/checks.yml # zizmor: ignore[self-repository]
    with:
      slow-tests: true
    secrets:
      registry-token: ${{ secrets.REGISTRY_TOKEN }}
```

- A job that calls a reusable workflow takes only a few keys, such
  as `needs:`, `if:`, `permissions:`, `with:` and `secrets:`. It has
  no `runs-on:`, no `timeout-minutes:` and no steps. Those belong to
  the jobs inside the reusable workflow.
- `required: true` on a secret checks only that the caller passes
  it, not that it holds a value. The job that uses the secret still
  fails on an empty one, as Env in [SKILL.md](../SKILL.md) says.
- Inside a reusable workflow, `github.workflow` holds the caller's
  name. A `concurrency` group built from it in both files makes the
  called workflow cancel its own caller. Set the group in the entry
  workflow only.
- When only one entry workflow would call it, write its jobs in that
  entry workflow.

## An entry workflow with a manual form

`workflow_dispatch` makes a workflow a form that a person fills in.
Each input is one field:

```yaml
on:
  workflow_dispatch:
    inputs:
      version:
        description: The version to release, such as 1.4.0.
        type: string
        required: true
      channel:
        description: Where the release goes.
        type: choice
        options: [beta, stable]
        default: beta
```

- A `choice` input takes only the listed values. A `string` input
  takes any text, so treat it as untrusted text: pass it to a step
  through `env:`, and check it in the script.
- The same inputs are the flags of `gh workflow run`:
  `gh workflow run release.yml -f version=1.4.0 -f channel=beta`.
  A renamed input breaks each script and doc that types that
  command.

## Find who uses a name

Search the repository for the name, with its docs and scripts:

```sh
rg -n --hidden --glob '!.git' '<name>' .
```

Then read what the default branch requires. A repository can require
checks in two places, so read both:

```sh
gh api 'repos/{owner}/{repo}/branches/<branch>/protection/required_status_checks' \
  --jq '.contexts'
gh api 'repos/{owner}/{repo}/rules/branches/<branch>' \
  --jq '.[] | select(.type == "required_status_checks")
        | .parameters.required_status_checks[].context'
```

`gh` fills in `{owner}` and `{repo}` from the checkout. The first
command prints the names that branch protection requires, and ends
with a 404 error when the branch has no protection. The second
prints the names that a ruleset requires, and prints nothing when no
ruleset requires one. When both print no name, the branch requires
no check.

- A job's key, such as `test`, is the name that `needs:` uses. Its
  check has the job's `name:` when the job sets one, and its key
  otherwise.
- A job inside a reusable workflow, and a job with a `matrix`,
  report under longer names.
- Read a check's real name from a run, such as with
  `gh pr checks <number>`, before you ask the user to require it.
- A badge, a `workflow_run` trigger in another workflow and a
  caller in another repository do not show up in every search. Ask
  the user when a workflow file looks like one that others call.

## Rename a name

1. Find each user of the name, as above.
2. Change the name and each user inside the repository in one pull
   request.
3. For a user outside the repository, ask the user first. Say which
   setting must change and in which order.

A required check is such a user. Its setting is not in the
repository, so it cannot change in the pull request. Renaming the
job `test` while branch protection still requires `test` leaves
every pull request waiting on a check that no job reports. The safe
order is: the user requires the new name too, the pull request
merges, and the user then drops the old name. A summing job, as
[workflow files](workflow-files.md) shows, removes the problem for
every job but itself.

An artifact has users too:

```yaml
# Bad: the upload was renamed, and the download still asks for the
# old name, so the publish job fails.
- uses: actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a # v7.0.1
  with:
    name: package
    path: dist/
# ... in the job that reads it:
- uses: actions/download-artifact@3e5f45b2cfb9172054b4087a40e8e0b5a5461e7c # v8.0.1
  with:
    name: dist
```

## A value inside a job

Steps of one job run on one machine, so a file that one step writes
is there for the next. A shell variable is not, since each `run:`
step starts a new shell:

```yaml
# Bad: VERSION is empty in the second step.
- run: VERSION=$(ci/version print)
- run: ci/package build "$VERSION"

# Good: the first step writes an output, and the second reads it.
- id: version
  run: echo "version=$(ci/version print)" >> "$GITHUB_OUTPUT"
- env:
    VERSION: ${{ steps.version.outputs.version }}
  run: ci/package build "$VERSION"
```

`$GITHUB_ENV` sets a variable for every later step of the job. Use
it only for a value that every later step needs, and never write
untrusted text to it, since a variable such as `LD_PRELOAD` changes
what later steps run.

## A value between jobs

Each job starts on a new machine. Nothing one job wrote is there for
the next, unless the first job hands it over:

```yaml
  build:
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    steps:
      - id: version
        run: echo "version=$(ci/version print)" >> "$GITHUB_OUTPUT"
    outputs:
      version: ${{ steps.version.outputs.version }}

  publish:
    needs: [build]
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    steps:
      - env:
          VERSION: ${{ needs.build.outputs.version }}
        run: ci/package publish "$VERSION"
```

- The reading job must list the first job in `needs:`. Without it,
  `needs.build.outputs.version` is empty, and no job fails.
  actionlint reports it as a property that is not defined.
- An output is a short string. Pass a file, such as a built package
  or a log, as an artifact that the first job uploads and the second
  downloads by name.
- A cache is no way to pass a result. The next job may find it
  empty, or find the files of an older run.
- GitHub does not send a job output that holds a secret. Each job
  that needs the secret reads it from `secrets` itself.

## A value into a reusable workflow

A reusable workflow reads only what it declares. The caller's `env:`
does not reach it:

```yaml
# Bad: the entry workflow sets `env: SLOW_TESTS: "true"` at its top,
# and the reusable workflow reads it. The value is empty there.
- run: ci/tests run --slow="$SLOW_TESTS"

# Good: the reusable workflow declares the input `slow-tests`, the
# caller passes it in `with:`, and the step reads the input.
- env:
    SLOW_TESTS: ${{ inputs.slow-tests }}
  run: ci/tests run --slow="$SLOW_TESTS"
```

- Pass each secret by name, as the caller in "A reusable workflow"
  does. `secrets: inherit` hands over every secret the caller can
  read, and a reader can no longer tell which ones the workflow
  uses.
- The called workflow gets the token rights of the job that calls
  it, and can only narrow them. When a job inside needs a write
  right, grant it on the calling job too.
- A value comes back only as an output that the reusable workflow
  declares under `on.workflow_call.outputs`. The caller reads it as
  `needs.<calling job>.outputs.<name>`.

## A secret into a composite action

A composite action cannot read the `secrets` context. The job that
uses it passes the secret as an input:

```yaml
# Bad, in action.yml: the action cannot read `secrets`.
- shell: bash
  env:
    NPM_TOKEN: ${{ secrets.NPM_TOKEN }}
  run: npm ci

# Good, in action.yml: the action declares an input and reads it
# through `env:`.
inputs:
  registry-token:
    description: Reads the private packages.
    required: true
runs:
  using: composite
  steps:
    - shell: bash
      env:
        NPM_TOKEN: ${{ inputs.registry-token }}
      run: npm ci

# Good, in the job: the step passes the secret by name.
- uses: ./.github/actions/setup # zizmor: ignore[self-repository]
  with:
    registry-token: ${{ secrets.NPM_TOKEN }}
```

Read an input through `env:` in a `run:` step, as the example does.
An input written as `${{ inputs.<name> }}` inside the script is
pasted into it before the shell reads it, the same as untrusted
text.
