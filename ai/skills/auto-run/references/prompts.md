# Prompts for a run's agents

Fill each `<...>`. Every brief names the skills the agent must load,
and you load them too. Start every brief with "Read <rules file>
first and follow it for the whole task. Write your full report to
<report file>.", except the two limited-input code reviewers below,
which get only the report-file line. `<rules file>` is the run's
`common.md`, from the auto hub's rules-file step in SKILL.md; it
holds the rules every agent gets and the ones reviewers also get.
`<design digest>` is the PR's file from build.md's Write a design
digest; for a card with no design, give the card instead and leave
out the Dictionary sentence.
`<suites summary>` is the PR's `<PR folder>/suites.txt`, from
build.md's Run the suites once per plan version, for the plan
version the agent reads.
`<Write in parts>` is the block in Write in parts below.
`<report file>` stands for a new file in the PR folder, such as
`<PR folder>/plan-review-1.md`. The first planner starts before that
folder exists, so give it a file in a scratch folder you make as
`ai/AGENTS.md` says.

## Contents

- Planner
- Write in parts
- Next part
- Fresh plan review
- Code review
- Revision message

## Planner

    Write an implementation plan for <PR name>.
    Applicable skills: create-plan, <domain skills>,
    self-documenting-code, behavior-focused-testing. Load each first and
    report any that are unavailable. Follow create-plan's "When you
    are a delegated agent" section. Read the vault's rules as
    `ai/AGENTS.md`'s Planning Docs says, and the repository's own
    `AGENTS.md`.

    Base: <branch> at <full commit>; for a child of an unbuilt
    parent, the commit of the parent's planned tree. Read: <roadmap
    page or card> and <parent plans>. Design: <design digest>, which
    holds the design passages this PR touches, the Dictionary and the
    design-edits entries they point to. Use the words the Dictionary
    defines in names and comments. Scope: <what this PR does and does
    not do>.

    Decisions, each labeled user-decided, orchestrator-proposed or
    inferred from code: <list>. Reserve the plan file with
    `planner new` and write these decisions into its
    `## Notes for agents` first, so a planner that stops still leaves
    a usable plan.

    Under `### Bugs to put back` in the notes, write a `plant` line
    for each bug the tests must catch, as the rules file tells
    reviewers. Run no test suite or linter; a script runs them once on
    your plan afterwards.

    List each place the plan differs from the design under
    `### Design edits to apply` in `## Notes for agents`. For each,
    give the design text it replaces and the new text.

    Report: plan paths, `planner check` result, changed lines (code,
    tests, other), choices you made, and anything that contradicts the
    design.

    <Write in parts>

Every revision goes to a new planner, with the revision message
below. The plan's `## Notes for agents` holds every decision, so the
new planner needs no earlier session.

## Write in parts

Add this to the end of every planner brief: the first planner, each
next part and each revision.

    Write the plan in parts, one part per planner. After each section
    or plan step you finish, run `pde-context --context`. It prints
    your context, such as `86k of 1M (9%)`. Once the first number is
    past 150k, stop. Before you stop, write each decision you made
    into the plan's `## Notes for agents`. Then end your report with
    `Left:` and what is left, such as "steps 5 to 9 and
    Verification". `planner check` fails until the last part is
    written, which is expected. When the command prints
    `no session ID` instead of a number, stop after every five plan
    steps.

## Next part

When a planner's report ends with `Left:`, start a new planner with
this. Repeat until a report has no `Left:` line.

    Continue the implementation plan <plan path>.
    Applicable skills: create-plan, <domain skills>,
    self-documenting-code, behavior-focused-testing. Load each first and
    report any that are unavailable. Follow create-plan's "When you
    are a delegated agent" section. Read the vault's rules as
    `ai/AGENTS.md`'s Planning Docs says, and the repository's own
    `AGENTS.md`.

    The planner before you stopped at its context limit. What is
    left: <the Left: list>. Read <roadmap page or card> and <parent
    plans>. Design: <design digest>. Read the plan as written so far
    with `rg` and `sed -n`, and write what is left. Keep the
    decisions in its `## Notes for agents`; change one only on
    evidence, and say so in your report.

    Report: plan paths, `planner check` result, changed lines (code,
    tests, other), choices you made, and anything that contradicts the
    design.

    <Write in parts>

## Fresh plan review

For a T1 plan, start one reviewer with this brief as it stands. For
T2 and T3, start one reviewer per skill, as pr-loop.md's Review tiers
says, and change the brief's Applicable skills line for each. The
`review-plan` reviewer gets `review-plan` and the language skills.
Each other reviewer gets `review-plan` and its own skill, such as
`review-plan, self-documenting-code`:

    Review an implementation plan as a fresh reviewer.
    Applicable skills: review-plan, <domain skills>,
    self-documenting-code, behavior-focused-testing. Read the vault's
    rules as `ai/AGENTS.md`'s Planning Docs says, and the
    repository's own `AGENTS.md`.

    Plan: <path> (base on its `Base commit:` line).
    Design: <design digest>. Test results: <suites summary>.
    What it does: <two sentences>. Check especially: <the ways it
    could lose the user's data or do the wrong thing>.

    Run `planner check` and export the tree. Check that the plan's
    `plant` lines catch the bugs most likely to hurt, and write a
    line for each claim you doubt.

## Code review

Start the code review's reviewers that pr-loop.md's Review tiers
names for the PR's tier, all at once, after the build. Each gets the
same change description and its own focus. When one
reviewer covers several skills, name each on its Applicable skills
line and give it each skill's focus:

    Review a code change before its pull request opens.
    Applicable skills: review-plan, <this skill>. Read the vault's
    rules as `ai/AGENTS.md`'s Planning Docs says, and the
    repository's own `AGENTS.md`.

    Change: branch <branch>, worktree <path>, `git diff <parent>
    HEAD`. Plan: <path>. Known: <findings to ignore, and why>.
    Test results: <suites summary>.

    Focus: <see below>.

- `review-plan` with the language skills: all of `review-plan`'s
  checks and each language skill's, with the race detector or type
  checker results in the suites summary, and `plant` lines for claims
  the plan's lines miss. T2 and T3 reviews are risky, so this
  reviewer also does the hand rehearsal in a scratch home that
  `review-plan`'s Step 3 asks of a risky code review.
- `self-documenting-code` with the language skills: all of
  `self-documenting-code`'s checks on the code and tests the change adds
  or touches, such as code shape, function names, comments and docs,
  and each language skill's docstring rules. Give the exact text for
  each change you ask for.
- `behavior-focused-testing`: the naming-mismatch and low-value
  checks in section 5 of `behavior-focused-testing`, and untested
  required behavior.

The `self-documenting-code` and `behavior-focused-testing` reviewers get
only what their own skills list, since each skill gives its fresh
reviewer the code and tests, not the plan or the run's constraints.
Leave out of their briefs `<rules file>`, `review-plan`, the sentence
on the vault's and the repository's rules, `Plan: <path>`, `Known:`
and `Test results:`. Keep only the report-file line, the run's safety
limits (read-only, install nothing, start no other agents, never ask
the user, run no whole test suite or linter, and reply in at most 20
lines starting with the report path), and the inputs their skills
name: `review-plan`'s Step 3 for `self-documenting-code`, and section 5
of `behavior-focused-testing` for the test reviewer (with the task in
two sentences).

## Revision message

Start a new planner with this whenever the plan needs changes, such
as after a review round or a design check. Before the build, leave
out the part in brackets.

    Revise the implementation plan <plan path>.
    Applicable skills: create-plan, <domain skills>,
    self-documenting-code, behavior-focused-testing. Load each first and
    report any that are unavailable. Follow create-plan's "When you
    are a delegated agent" section. Read the vault's rules as
    `ai/AGENTS.md`'s Planning Docs says, and the repository's own
    `AGENTS.md`.

    [<Plan> is built: branch <branch>, HEAD <commit>. Do not touch
    the worktree.] Revise the plan only, and apply only the items
    below; the reviewers' reports in <report files> give their
    evidence. Design: <design digest>.
    `planner check` must pass. Run no test suite or linter, since a
    script runs them once on the revised plan. Update the `plant` lines
    a fix changes, without running them.

    Required: <numbered, each with evidence and the fix>.
    Decided: <optional items you chose, and how reviewers' conflicts
    were settled>. Record each decision in the plan's
    `## Notes for agents`.

    Report: new size, changed `plant` lines,
    `planner check` result, and anything not applied and why.

    <Write in parts>
