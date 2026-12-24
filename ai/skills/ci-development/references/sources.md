# Sources

Read this when a rule in [SKILL.md](../SKILL.md) is unclear, or when
a guide seems to disagree with it. Each section quotes the published
guides a group of rules comes from. This skill wins over a guide
where the two differ.

## Contents

- The guides
- Pinning
- Token rights
- Untrusted text and triggers
- Secrets
- Time limits and replaced runs
- Required checks
- Reruns
- Speed, order and caches
- The build is a command in the repository
- Scripts
- Linters
- Rules with no published source

## The guides

- GitHub: "Secure use reference", GitHub's hardening guide for
  Actions,
  <https://docs.github.com/en/actions/reference/security/secure-use>
- GitHub events: "Events that trigger workflows",
  <https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows>
- GitHub checks: "Troubleshooting required status checks",
  <https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks>
- GitHub concurrency: "Control the concurrency of workflows and
  jobs",
  <https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency>
- GitHub secrets: "Using secrets in GitHub Actions",
  <https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/use-secrets>
- GitHub contexts: "Contexts reference",
  <https://docs.github.com/en/actions/reference/workflows-and-actions/contexts>
- gh: the manual of GitHub's command-line tool, at
  <https://cli.github.com/manual/gh_run_rerun> and
  <https://cli.github.com/manual/gh_run_view>
- Scorecard: the checks of OpenSSF Scorecard,
  <https://github.com/ossf/scorecard/blob/main/docs/checks.md>
- zizmor: the audit rules of the zizmor workflow linter,
  <https://docs.zizmor.sh/audits/>
- zizmor usage: the page on how to run zizmor,
  <https://docs.zizmor.sh/usage/>
- actionlint: its list of checks,
  <https://github.com/rhysd/actionlint/blob/main/docs/checks.md>
- Fowler: Martin Fowler, "Continuous Integration",
  <https://martinfowler.com/articles/continuousIntegration.html>
- Google: "Software Engineering at Google", chapter 23,
  <https://abseil.io/resources/swe-book/html/ch23.html>
- GitLab: "Pipeline efficiency",
  <https://docs.gitlab.com/ci/pipelines/pipeline_efficiency/>
- Scientific Python: the GitHub Actions page of its development
  guide,
  <https://learn.scientific-python.org/development/guides/gha-basic/>
- Shell guide: Google's Shell Style Guide,
  <https://google.github.io/styleguide/shellguide.html>
- apt: the `apt.conf(5)` manual page,
  <https://manpages.debian.org/bookworm/apt/apt.conf.5.en.html>
- Potts: Kieran Potts, "TS-60: GitHub Actions", one person's
  standard, <https://kieranpotts.com/standards/060.html>
- Dukes: Tyler Dukes, "GitHub Actions Style Guide", one person's
  guide,
  <https://tydukes.github.io/coding-style-guide/02_language_guides/github_actions>

## Pinning

- GitHub: "Pin references to actions to a commit SHA in your
  workflow files."
- Potts: "Best practice is to specify a commit SHA, rather than a
  branch or version tag."
- zizmor: "Pin the container.image: value to a specific SHA256
  image registry hash."
- Scorecard: "For Dockerfiles used in building and releasing your
  project, pin dependencies by hash."
- zizmor, on tools a step installs: "Add the package to a manifest
  that produces a lockfile (e.g. a Gemfile or package.json), commit
  the resulting lockfile, and install via the corresponding
  lockfile-aware command (bundle install, npm ci, etc.)."
- Scientific Python, on updates to pinned actions: "You can also use
  SHA's and dependabot will respect that too."

## Token rights

- GitHub: "It's good security practice to set the default permission
  for the GITHUB_TOKEN to read access only for repository contents."
- Scorecard: "Set any required write permissions at the job-level.
  Only set the permissions required for that job; do not set
  `permissions: write-all` at the job level."
- zizmor: "In general, permissions should be declared as minimally
  as possible, and as close to their usage site as possible."

## Untrusted text and triggers

- GitHub: "For inline scripts, the preferred approach to handling
  untrusted input is to set the value of the expression to an
  intermediate environment variable."
- actionlint: "The remediation of such script injection is passing
  potentially untrusted inputs via environment variables."
- GitHub: "Avoid using the pull_request_target workflow trigger if
  it's not necessary."
- zizmor: "Never run PR-controlled code in the context of a
  pull_request_target-triggered workflow."
- Potts: "whenever you use pull_request_target in a workflow, the
  workflow's jobs MUST NOT check out, build, or run the repository's
  code."
- GitHub events, on the `pull_request` event: "With the exception of
  GITHUB_TOKEN, secrets are not passed to the runner when a workflow
  is triggered from a forked repository. The GITHUB_TOKEN has
  read-only permissions in pull requests from forked repositories."

## Secrets

- GitHub: "Sensitive data should never be stored as plaintext in
  workflow files."
- zizmor: "In general, users should avoid loading the entire secrets
  context. Secrets should be accessed individually by name."
- GitHub secrets: "Secrets cannot be directly referenced in if:
  conditionals."
- GitHub events: "Workflows triggered by Dependabot pull requests
  are treated as though they are from a forked repository, and are
  also subject to these restrictions."

## Time limits and replaced runs

- Potts: "It is RECOMMENDED to specify shorter timeouts, appropriate
  for each job."
- zizmor: "Include a concurrency setting in your workflow that sets
  the cancel-in-progress option either to true or to an expression
  that will be true in most cases."
- GitHub concurrency: "By default, any existing pending job or
  workflow in the same concurrency group will be canceled and the
  new queued job or workflow will take its place."
- GitHub concurrency, on a group name that ends in the run ID: "if
  github.head_ref is undefined, the concurrency group will fallback
  to the run ID, which is guaranteed to be both unique and defined
  for the run."
- GitHub concurrency: "concurrency group names must be unique across
  workflows to avoid canceling in-progress jobs or runs from other
  workflows."

## Required checks

- GitHub checks: "Successful check statuses are success, skipped,
  and neutral."
- GitHub checks, on a job that depends on a failed job: "The
  dependent job is skipped and may not block merging". Its fix: "Use
  always() with needs for required checks that depend on other
  jobs."

## Reruns

- GitHub contexts, on `github.run_id`: "This number does not change
  if you re-run the workflow run."
- GitHub contexts, on `github.run_attempt`: "This number begins at 1
  for the workflow run's first attempt, and increments with each
  re-run."
- gh, on `gh run rerun --failed`: "Rerun only failed jobs, including
  dependencies". On `gh run view --attempt`: "The attempt number of
  the workflow run".

## Speed, order and caches

- Fowler: "For most projects, however, the XP guideline of a ten
  minute build is perfectly within reason."
- Google: "To minimize the cost of bugs, CI encourages us to use
  fast feedback loops."
- GitLab: "Design pipelines so that jobs that can fail fast run
  earlier. For example, add an early stage and move the syntax,
  style linting, Git commit message verification, and similar jobs
  in there."
- GitLab: "Another optimization method is to cache dependencies. If
  your dependencies change rarely, caching can make pipeline
  execution much faster."
- Fowler, on caches: "It can be useful to cache build products, but
  they should always be treated as disposable".

## The build is a command in the repository

- Fowler: "Any instructions for the build need to be stored in the
  repository, in practice this means that we must use text
  representations."
- Fowler: "Once the source is in my environment, I execute a command
  to build the product."
- Scorecard: "Check-in scripts that run all the tests in your
  repository."
- Google: "Hermetic test success should not depend on the user
  running the test."

## Scripts

- Shell guide: "Shell should only be used for small utilities or
  simple wrapper scripts."
- Shell guide: "If you are writing a script that is more than 100
  lines long, or that uses non-straightforward control flow logic,
  you should rewrite it in a more structured language now."
- Shell guide: "The ShellCheck project identifies common bugs and
  warnings for your shell scripts. It is recommended for all
  scripts, large or small."
- Shell guide: "All error messages should go to STDERR."

## Linters

- actionlint: "Note that actionlint focuses on catching mistakes in
  workflow files." Also: "actionlint runs shellcheck for scripts at
  `run:` step in a workflow."
- zizmor, on five of its audits. `unpinned-uses`: "all repositories
  must be pinned by SHA reference". `excessive-permissions`: "Detects
  excessive permissions in workflows, both at the workflow level and
  individual job levels." `artipacked`: "Detects local filesystem git
  credential storage on GitHub Actions". `template-injection`:
  "Detects potential sources of code injection via template
  expansion." `dangerous-triggers`: "Detects fundamentally dangerous
  GitHub Actions workflow triggers."
- zizmor usage, on offline mode: "will not perform any audits that
  require online access (e.g. to the GitHub API)." The audits page
  marks four audits as not working offline.
- zizmor, on `impostor-commit`: "Detects commits within a repository
  Git's network that are not present on the repository itself, also
  known as "impostor" commits."

## Rules with no published source

These rules come from reviews of real repositories, not from a
guide. Most name the failure they fixed there:

- A job runs one command that also runs locally. Most failed runs in
  one review were format errors that a local run catches.
- Tests are found by a pattern, and a runner refuses an empty run. A
  typed list of test files had dropped a file, and the job still
  passed.
- One summing job is the required check, in place of a list of job
  names. A pull request had merged with a failed job, because no
  check was required.
- A flaky failure is reported, and a passing second run does not
  replace it. A flaky test had failed the default branch's run with
  no change to the code.
- The default branch's last run is read before work starts, so a
  failure that was already there is told apart from a new one.
- A command starts as an argument list with a time limit, and a
  script keeps each check's log and seconds.
- A step reads only the package sources it needs. A third-party
  source that the job did not need had failed a job before any test
  ran. The retry is apt's own setting: "If this is non-zero APT will
  retry failed files the given number of times."
- A pull request that changes its own checks says so in its
  Overview, since the changed copy is the one that runs.
