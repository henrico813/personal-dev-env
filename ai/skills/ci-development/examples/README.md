# Example workflow

[workflow.yml](workflow.yml) is one GitHub Actions workflow that
follows the rules of this skill. It is an example to read, not a
file to copy whole: take the parts a repository needs.

GitHub runs only the files under `.github/workflows/`, so this file
never runs here.

| Lines to look at | Rule |
| --- | --- |
| `permissions:` at the top | Token rights are read-only for every job |
| `concurrency:` | A new push cancels a pull request's older run, and no run on `main` |
| `timeout-minutes:` on each job | No job can hang for hours |
| `uses:` with a SHA and a version comment | Actions are pinned |
| `persist-credentials: false` | Checkout keeps no token on the runner |
| `run: make check` | The job is one command that also runs locally |
| `env:` in the `title` job | Untrusted text never sits inside a script |
| The `ci-ok` job | One job sums up the others for branch protection |

The workflow calls `make lint`, `make check` and `./ci/check-title`,
which stand for a repository's own commands. They are not in this
folder.

## Check the example

Both linters take a file's path, so run them on the file from this
folder:

```sh
uvx zizmor --offline workflow.yml
uvx --from actionlint-py actionlint workflow.yml
```

zizmor prints "No findings to report", and actionlint prints
nothing and exits 0.
