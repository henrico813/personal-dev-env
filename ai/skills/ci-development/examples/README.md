# Example workflows

Two examples follow the rules of this skill. They are examples to
read, not files to copy whole: take the parts a repository needs.
GitHub runs only the files under `.github/workflows/`, so no file
here ever runs. Look each action's SHA up again before you use a
`uses:` line from here, since the versions here go out of date.

Start from the small example. Take a part from the larger one only
for the reason that "The five parts" in [SKILL.md](../SKILL.md)
gives for it.

## The small example

[workflow.yml](workflow.yml) is a whole CI setup for a small
repository: one entry workflow plus scripts. It has no summing job,
since it stands for a repository that requires no check.

| Lines to look at | Rule |
| --- | --- |
| `on:` | The triggers are the entry workflow's parameters |
| `permissions:` at the top | The default policy: token rights are read-only for every job |
| `concurrency:` | A new push cancels a pull request's older run, and cancels no run on `main` |
| `# Policy`, `# Env`, `# Work`, `# Results` | Every job has its layers in the same order |
| `timeout-minutes:` on each job | No job can hang for hours |
| `uses:` with a SHA and a version comment | Actions are pinned |
| `persist-credentials: false` | Checkout keeps no token on the runner |
| `run: make check` | The job is one command that also runs locally |
| `env:` in the `title` job | Untrusted text never sits inside a script |
| `if: ${{ !cancelled() }}` | A failed run keeps its logs |

The workflow calls `make lint`, `make check` and `ci/title check`,
which stand for a repository's own commands. They are not in this
folder.

## The larger example

The folder [larger](larger) shows every part, for a repository where
CI and a release run the same checks:

| File here | Its place in a repository | Part |
| --- | --- | --- |
| [larger/ci.yml](larger/ci.yml) | `.github/workflows/ci.yml` | Entry workflow, started by a push or a pull request |
| [larger/release.yml](larger/release.yml) | `.github/workflows/release.yml` | Entry workflow, a manual form |
| [larger/checks.yml](larger/checks.yml) | `.github/workflows/checks.yml` | Reusable workflow, called by both |
| [larger/setup/action.yml](larger/setup/action.yml) | `.github/actions/setup/action.yml` | Composite action, used by three jobs |

| Lines to look at | Rule |
| --- | --- |
| `uses: ./.github/workflows/checks.yml` in two files | A reusable workflow has two callers |
| `inputs:` and `outputs:` in `checks.yml` | A reusable workflow declares what passes in and out |
| `with:` in `release.yml` | The caller passes an input by name |
| `uses: ./.github/actions/setup` in three jobs | A composite action holds setup that jobs repeat |
| `name: package`, uploaded and downloaded | A file passes between jobs as an artifact, by its name |
| `outputs:` as the last key of `build` | A small value passes between jobs as an output |
| `workflow_dispatch` inputs in `release.yml` | A manual run is a form, with a `choice` field |
| `permissions:` and `environment:` in `publish` | A job states only the policy that differs |
| The `ci-ok` job in `ci.yml` | One job sums up the others, only where a branch requires checks |

## Check the examples

Both linters take a file's path, so run them on the small example
from this folder:

```sh
uvx zizmor --offline workflow.yml
uvx --from actionlint-py actionlint workflow.yml
```

The larger example's files refer to each other by their places in a
repository. Copy them there in a scratch folder first:

```sh
work=$(mktemp -d ~/.local/state/pde-work.XXXXXX)
git init --quiet "$work"
mkdir -p "$work/.github/workflows" "$work/.github/actions/setup"
cp larger/*.yml "$work/.github/workflows/"
cp larger/setup/action.yml "$work/.github/actions/setup/"
cd "$work"
uvx zizmor --offline .github
uvx --from actionlint-py actionlint
```

Each time, zizmor prints "No findings to report", and actionlint
prints nothing and exits 0. Delete the scratch folder afterwards.
