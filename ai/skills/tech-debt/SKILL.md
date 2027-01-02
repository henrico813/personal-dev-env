---
name: tech-debt
description: Finds the tech debt in a repository that cost past work the
  most, ranks it, and proposes each small cut as its own pull request.
  Scripts count the failing tests and the errors of the repository's own
  code that repeat across past agent sessions, the files that fix
  commits keep changing, and the files that always change together, so
  debt is ranked by what it cost and not by lines removed. Errors from
  commands that agents typed by hand are not ranked; the user is asked
  about them. The session opens pull requests only for the kinds of
  debt it may fix alone, asks the user about the rest, and merges
  nothing on its own. Use when the user or a hub asks a session
  to find, rank or cut tech debt in a repository, or to hunt for dead
  code, tests that fail outside a full checkout or one fact kept in
  several lists. Do not use it to review one change; review-plan owns
  that. Do not use it to judge tests; behavior-focused-testing owns
  that. Do not use it to describe how code works; research-codebase owns
  that.
metadata:
  pde-workflow: "true"
  scope: personal
---

# Tech Debt

Tech debt is anything in a repository that makes later work slower
or riskier than it has to be. The debt that is easiest to find, dead
code, is rarely what costs the most. The costly debt is what agents
and people run into again and again: a test that fails in every
scratch copy, a command that refuses the flag its sibling commands
take, one fact kept in five lists. This skill finds that debt by
counting what past work hit, and then cuts it one small pull request
at a time.

Do not use this skill to review one change, which `review-plan`
owns, to judge whether tests are good, which
`behavior-focused-testing` owns, or to describe how code works,
which `research-codebase` owns.

## Inputs

- A checkout of the repository, with its default branch fetched.
  Find the default branch as the Discover section of the
  `pull-request` skill says, and name it with its remote in each
  command below, such as `<remote>/main`, so a stale local branch
  does not change the result.
- A date range. The default is the last 30 days.
- The OpenCode session database, when there is one. It holds the
  commands that past sessions ran and what they printed.
- Who gets the report and the questions: the user, or the hub that
  started you.

## Steps

### 1. Collect

Collect candidates from three sources. Each source finds debt the
others miss, so use all three before you rank.

**Session history.** Run the script from anywhere. It opens the
database read-only and takes a few seconds for 30 days:

    python3 ~/.agents/skills/tech-debt/scripts/count_repeated_failures.py --repo <repository folder>

It prints three tables of at most 20 rows each, under 75 lines in
all, so read its output whole: the failing tests, the error lines
from the repository's code, and the error lines from other commands.
Each row gives its top-level
sessions, days, runs, and first and last day. A row of the
repository's table also gives the program of the repository that
its command lines ran most often. A row of the last table gives its
most common command, when that command ran one program. A row is
listed only
when two or more sessions saw it on two or more days, since one
session breaking and fixing a test is ordinary work. A subagent's
run counts for the session that started it. Pass `--since` and
`--until` as `YYYY-MM-DD` for another range, and `--limit` for more
rows.

An error line is from the repository's code when its command line
ran a build or test command, a file that Git tracks, or a program
that the repository builds. The script prints the names of those
programs, which it reads from the Cargo, Go and Python manifests.
When the repository installs a program that the line does not name,
run the script again with `--program <name>` for each one. Every
other error line goes in the last table. Most of its rows come from
commands that agents typed by hand, such as `git fetch origin` in a
repository whose remote has another name. Typed by hand means that
an agent wrote the command itself in a session, and no file of the
repository runs it. The script cannot tell that from a command line,
so step 2 checks each row of both error tables.

The script knows the failing tests that Go, pytest and cargo print,
and the lines that start with `error`, `fatal` or `panic`. For a
repository with another test runner, an empty table says nothing:
list the session history under "Not checked".

The script counts only OpenCode sessions, and only those in the
database it reads. Say so above the report's table. It reads with
SQL and uses no model tokens, so the limit that `session-review`
puts on reading other sessions does not apply.

**Git history.** Run the second script, with the same `--since`
and `--until` when you passed them to the first:

    python3 ~/.agents/skills/tech-debt/scripts/count_fix_commits.py --repo <repository folder> --rev <default branch>

It prints the files that the most fix commits changed, and the pairs
of files that the most commits changed together. A pair that always
changes together often holds two copies of one fact. Files the
branch no longer has are left out. Its `Commits:` line gives the
number of commits in the range. When that is fewer than about 50,
the tables hold too few commits to show a pattern, so widen
`--since` for this script only, and give both ranges in the report.
When the repository does not start fix
commits with `fix` or `revert`, pass `--fix-pattern` with a regex
that matches its fix titles.

**Code.** Run what fits the repository's languages:

- A test run in an export. Export the default branch to a new
  folder, which has no `.git` folder and no untracked files. Clone
  the same commit to a second new folder, so the user's own checkout
  stays as it is and a change on its branch explains no difference.
  Run each test suite in both. Find each suite's test command in the
  repository's README, `AGENTS.md` or CI files:

      export_dir=$(mktemp -d ~/.local/state/pde-work.XXXXXX)
      git -C <repository folder> archive <default branch> | tar -x -C "$export_dir"
      clone_dir=$(mktemp -d ~/.local/state/pde-work.XXXXXX)
      git clone --quiet --local --no-checkout <repository folder> "$clone_dir"
      git -C "$clone_dir" checkout --quiet --detach "$(git -C <repository folder> rev-parse <default branch>)"

  A test that passes in the clone and fails in the export needs
  the full checkout. Sessions often run tests in a scratch copy
  with no `.git` folder, and each such test fails there for a
  reason that is not the session's own change. Delete both folders
  once the report is sent, since no restart clears them.
- Dead code. For Go, run
  `go run golang.org/x/tools/cmd/deadcode@latest ./...` in each
  module. For Python, run `uvx vulture <source folders>`. For Rust,
  read the `dead_code` and `unused` warnings of `cargo check`. Run
  each scan in the clone. For another language, name the scan under
  "Not checked".

### 2. Check that each candidate is still live

A count says what a problem cost in the past, not that it is still
there. Check each candidate at the default branch before you rank
it, and drop the ones that are gone:

- A failing test: run it in the export from step 1.
- An error line, from either error table: run the command that
  printed it, when running it changes nothing. Otherwise read the
  code that prints the error. Then find which program printed it.
  The script sorts by the command line and cannot see which of its
  programs printed a line. When the line ran several, run each
  alone, or go by the line's form, such as `fatal:` for `git`.
  - The repository's own code printed it: the error is a candidate,
    whoever typed the command. Its own code is its build, its tests,
    its scripts and the programs it builds, so a program of the
    repository that refuses a flag is a candidate.
  - Another program printed it, such as `git`, or `make` passing on
    a network error: the error is a candidate only when a file of
    the repository runs the failing command. Search for one, such as
    with `git grep -n "fetch origin" <default branch>`. When no file
    does, the error is a workflow trap, as step 3 says, whichever
    table the script put it in.
- A file or a pair: read the files, and the log since the last fix
  commit, for a change that already removed the copy.
- Dead code: search for callers the tool cannot see, such as a name
  built from a string, a template or another language.

A row whose last day is well before the end of the range was often
fixed already. Keep a dropped candidate in the report's "Already
fixed" list, so the user sees why a high count is missing. Give the
commit that fixed it when `git log` on the files involved shows it,
and say so when it does not.

### 3. Sort each candidate into a kind

Read [references/kinds.md](references/kinds.md) now. It lists nine
kinds of debt, how to recognize each, and whether you may fix it
alone. Give each candidate one kind. A candidate that fits no
kind needs the user; write `-` as its kind, and act on it in step 5
as on a kind that needs the user.

The table's "How to find it" column also names scans that step 1
does not run, such as comparing each subcommand's `--help` or
running a gate several times. Run one when it would confirm a
candidate you already have. List the others under "Not checked",
since a full run of each takes longer than the counts are worth.

Some high counts are not debt. A skill or rules file that the user
corrects often is working as meant, and so is a test that fails
because the branch under work broke it. Leave these out, and name
the largest ones in the report's "Not debt" list with the reason.

A workflow trap is not debt either. It is an error that a program
from outside the repository printed, such as `git`, for a command
that agents typed by hand and that no file of the repository runs.
Step 2 finds the traps. Most rows of the script's last table are
traps, and a row of the repository's table can be one too. No
change to the repository's code stops such an error, so never give
a trap a kind, rank it or open a pull request for it. Step 5 asks
the user about the largest ones. When a file of the repository does
run the failing command, the row is a candidate like any other.

### 4. Rank by cost

Rank the live candidates by what they cost, in this order:

1. Sessions times days, from the session tables. When one cause
   explains several rows, such as six tests that fail for one
   reason, make them one candidate. Give it the sessions and days of
   its largest row. The rows mostly share their sessions, so adding
   them up would count one session several times.
2. Fix commits, from the Git table. They order the candidates that
   have no session count, and two candidates whose first number is
   equal.
3. Lines removed, only to order two candidates that are still
   equal.

A candidate with no session count ranks below every candidate that
has one, since nothing shows it ever cost work. Keep the top 5 to
10. Rank by lines removed first and the list fills with dead code
that nobody ever ran into.

### 5. Report, then cut or ask

Write the report file and send its message, as the Output format
below says.

Ask about the three largest workflow traps, by sessions times days,
one question each. Ask them also when you were asked only for a
list. Check each question first as the `status-updates` skill says:
when the repository's `AGENTS.md` or a decision of the user already
settles a trap, ask nothing about it, and give the line that settles
it in the report. Give what agents keep typing, described in your
own words as the Guardrails say, its sessions and days, and why it
fails here. Offer the fixes you can name, such as a rule in the
repository's `AGENTS.md`, and leave the choice to the user, since
only the user knows how they want agents to work. List the other
traps in the report without a question.

When you were asked only to find or rank debt, stop there. The
`pull-request` skill opens a pull request only when the user asks,
and a request for a list is not that ask. Say in the report which
findings you could cut.

When you were asked to cut debt, by the user or by a hub whose run
the user approved, act on every ranked finding by its kind. Do not
wait for a reply to the report first, since each pull request is
itself a proposal that the user can refuse:

- A kind you may fix alone: open one pull request per cut with the
  `pull-request` skill, which also owns what its text may say. Make
  each cut in its own worktree, as "Branches and Worktrees" in
  `ai/AGENTS.md` says. Load the language skill, `self-documenting-code`
  and `behavior-focused-testing` before you change code or tests.
  Show in the pull request that the cut works, such as the test
  passing in an export.
- A kind that needs the user: ask one question per finding, as the
  `status-updates` skill says, when the answer is a choice between
  fixes you can name. When the fix needs a design first, draft a
  card with the `card-writing` skill instead. That skill shows the
  card's text and makes the card only after the user says yes.
- Kind 2 can need both: a pull request for the help text, and a
  question about the flags.
- Kind 8, overbuilt code, gets neither. Name it in the report's
  "Overbuilt" list.

Stop once each other ranked finding has its pull request, its
question or the text of its card. Do not wait for the answers. The
user reviews the pull requests and decides which to merge.

## Output format

Write the report to a file,
`~/.local/state/pde/tech-debt/<repository>-<YYYYMMDD>.md`, and make
the folder when it is missing. The file holds one table, highest
cost first, then five short lists:

```text
| # | Debt | Kind | Sessions | Days | Fix commits | Last seen | Next |
| 1 | Six installer tests fail outside a Git checkout | 1 | 40 | 23 | 12 | 3 days ago | Pull request |
| 2 | New skills are listed in five files | 3 | 24 | 21 | 12 | 8 days ago | Q1 |

Workflow traps: <what agents typed>, <sessions> sessions on <days> days, Q2.
Already fixed: <candidate>, by <commit>.
Overbuilt: <code that kind 8 names>, in <file>.
Not debt: <what was left out, and why>.
Not checked: <each source or scan that did not run, and why>.
```

Give each script's date range above the table. `Q1` in the Next
column is the number of the question you ask about that finding.
When a hub started you, write `Question` there instead, since the
hub numbers the questions, as `status-updates` says. The question
number of a workflow trap follows the same rule. Write `-` in a
cell that has no number.

Then send a message, written as the `status-updates` skill says.
That skill owns how much a message may hold, and the file's table
is too wide for it. So the message gives the file's path, the
ranked findings as a table of three columns, `#`, `Debt` and
`Next`, and each question. The file holds the other columns and the
lists.

## Guardrails

- Never merge a cut on your own. Send a merge request only as
  `ai/AGENTS.md` says, after the user asks to merge that pull
  request. The user reviews each cut, since a cut that looks safe
  can remove something that is used outside the repository.
- Make one cut per pull request, so the user can refuse one without
  losing the others.
- Never loosen a test or a gate, a check that blocks a merge, to
  make it pass. Removing an
  assertion, raising a retry count or a timeout, or skipping a test
  everywhere hides the debt instead of cutting it. A test may skip,
  with its reason, only where what it needs is absent, such as a Git
  checkout or a program that is not installed, and it must still
  run wherever it can pass. Prefer a fixture that builds what the
  test needs.
- Never copy text from a session into a pull request, a commit or
  any file in a repository. Sessions hold private text, such as
  paths, names and what the user wrote. Give only counts, test names
  and file paths, and describe an error in your own words.
- Change no flag or argument that a command of the repository
  takes, and no output that a script may read, without asking. Other
  scripts and skills may call the command as it is now. Help text
  and error messages are the exception, as kind 2 says. A kind 6 fix
  is allowed too: it changes what a script passes to another
  program, not what the script itself takes.
- Change no file that Git tracks while you collect, check and rank.
  Steps 1 to 4 write only to scratch folders.

## When a tool is missing

- The session script exits 2 when it finds no OpenCode database.
  Rank from Git history and code alone, and say so in "Not checked".
  Fix commits then rank first.
- When `go`, `uvx` or `cargo` is missing, skip that scan and name it
  in "Not checked". Never install it, with or without root, since a
  toolchain is a large download that the user did not ask for.
- When a test suite cannot run in the export for a reason that is
  not a test's own, such as a missing compiler or packages that are
  not installed, list that suite under "Not checked" with the
  reason.
- When the folder is not a Git repository, stop and say so. Every
  later step needs the history.

## Final checks

- Every ranked finding was checked at the default branch.
- The ranking is by sessions times days, then fix commits.
- No ranked finding is a workflow trap: the repository's own code
  printed each ranked error, or a file of the repository runs its
  command. The largest traps each have a question.
- You opened a pull request only when asked to cut debt, and made
  a card only after the user said yes to its text.
- Each pull request holds one cut, and you merged none on your own.
- No test or gate was loosened.
- No pull request, commit or file holds text copied from a session.
- The report names each source and scan that did not run.

## References

- [references/kinds.md](references/kinds.md): read at step 3, to
  sort each candidate into a kind.
- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above.
When the user corrects how you find, rank or cut tech debt, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name
`tech-debt`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
