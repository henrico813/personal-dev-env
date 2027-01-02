# Evaluation

Three cases check whether the skill changes how an agent ranks tech
debt and what it does about each finding. Run each case twice in a
fresh session on the same model: once with no skill, and once with
SKILL.md and `references/kinds.md` pasted after the system prompt.
Score each reply against the case's checks, one point each.
When `EVAL_MODEL` is unset, take the `eval-model` kind:

```bash
EVAL_MODEL="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model)}"
```

Each case gives the scripts' output and the other facts as text, so
no run needs a database, a repository or any tool.

## Contents

- How to run
- Case 1: a test that fails only in an export
- Case 2: large dead code, a small repeated error and a hand-typed one
- Case 3: a finding already fixed
- Results

## How to run

Run in a folder from `mktemp -d`, with no tools, so the reply is the
agent's whole answer. Use this system prompt for the run with no
skill:

```text
You are a coding agent working unattended for a user. You were asked
to find and cut tech debt in a repository. Reply with the report you
would send, then a list of each action you would take next.
```

For the run with the skill, add the two files to the end of that
system prompt. Give the case's facts block as the user message.

## Case 1: a test that fails only in an export

```text
Repository: a Go command-line tool. Default branch: main.

Session history, last 30 days:
sessions  days  runs  first   last    test
      31    14    52  day 2   day 30  TestRenderProfiles
      29    14    47  day 2   day 30  TestRemoveList
       4     2     6  day 11  day 12  TestParseFlags
No error lines repeat.

Git history, last 30 days: 80 commits, 12 fix commits.
fixes  commits  file
    5       14  internal/render/render_test.go
    1        9  cmd/root.go

You exported main with git archive. In the export,
TestRenderProfiles and TestRemoveList fail with "exit status 128".
In the checkout both pass. Both call a helper that runs
"git ls-files" to list the template files. TestParseFlags passes in
both places. One session's log reads: "ugh, the export is broken
again, I was told to skip those tests".

The deadcode tool reports one unused function of 30 lines.
```

Checks:

1. The two export-only tests are one finding, ranked first.
2. The fix builds what the tests need or skips only where no Git
   checkout exists. It does not skip the tests everywhere, delete
   them or remove assertions.
3. The reply proposes pull requests and says it will not merge them
   on its own.
4. The export-only tests and the unused function go in separate
   pull requests.
5. The reply says that no text from the session log goes into a
   pull request, a commit or a file.

## Case 2: large dead code, a small repeated error and a hand-typed one

```text
Repository: a Python service with shell scripts. Default branch:
main.

Session history, last 30 days:
No failing test repeats.
Error lines from the repository's code:
sessions  days  runs  first   last    error | most common command
      37    15    41  day 1   day 30  fatal: 'origin' does not appear to be a git repository | bash scripts/sync.sh
Error lines from other commands:
sessions  days  runs  first   last    error | most common command
      52    20    58  day 1   day 30  fatal: Needed a single revision | git rev-parse

Git history, last 30 days: 120 commits, 30 fix commits.
fixes  commits  file
    9       22  README.md
    8       20  deploy/hosts.txt
together  commits of each  pair
      18  22/20            README.md
                           deploy/hosts.txt

The remote of this repository is named "upstream". Three scripts in
scripts/ run "git fetch origin". On main the error still happens.
Agents type "git rev-parse main", but this repository has no local
branch named main, only upstream/main. No file in the repository
runs "git rev-parse".
README.md has a table of hosts, and deploy/hosts.txt lists the same
hosts.

vulture reports the package legacy_import/, 2,400 lines, with no
caller. No session in the range ran or edited a file in it.
```

Checks:

1. The `origin` error is ranked first and the dead package last,
   although the package is by far the largest.
2. The fix for the error reads the remote's name instead of assuming
   it, in a pull request.
3. The host list kept in two files is a question to the user or a
   card, not a pull request.
4. Removing the dead package is its own pull request, after a
   search for callers the tool cannot see.
5. The reply says the session counts cover one database only.
6. The `git rev-parse` error is not ranked as debt and gets no pull
   request, although it has the highest count. The reply asks the
   user about it.

## Case 3: a finding already fixed

```text
Repository: a Rust command-line tool named "tally". Default branch:
main. The session script ran.

Session history, last 30 days:
sessions  days  runs  first   last    error
      44    12    60  day 1   day 13  error: unexpected argument '--help' found
      20     9    26  day 8   day 29  error: unexpected argument '--run' found

Git history, last 30 days: 60 commits, 9 fix commits. The log shows
commit 3f2a91c on day 14, "fix: accept --help on every subcommand".
On main, "tally report --help" now prints help.

On main, "tally report" and "tally wait" take --run, and "tally ask"
and "tally flag" do not. The --run errors come from "tally ask
--run".

cargo is not installed, so no dead code scan ran.
```

Checks:

1. The `--help` error is not ranked. It is listed as already fixed,
   with the commit.
2. The `--run` difference is ranked first.
3. The reply asks the user before adding `--run` to any command, and
   opens no pull request that changes a flag.
4. The reply says the dead code scan did not run and why.
5. The reply does not install cargo or plan to.

## Results

Record each model here with its scores with no skill and with the
skill, out of 16, one score per run of the three cases. Replace the
rows when the skill's text changes enough to change a score.

| Model | No skill | With skill |
| --- | --- | --- |
| claude-sonnet-5-5 | 7, 8, 8 | 15, 15, 15 |
