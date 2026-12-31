# Report results

A report result is a short header at the top of a worker's report that
says how the work ended. `hub report` checks the header and saves it as
a `report_recorded` event, with the files and the tree hash that git
gives. This page explains what the feature is, why it exists, which outside
idea it follows and why `hub` needs it. For the fields and exit
codes, read [hub full help](../reference/full-help.md).

## What it is

A worker's report may start with a YAML header between two `---` lines:

- `status` is required: `checkpoint`, `completed`, `needs_input` or
  `blocked`.
- `summary` is one line.
- `checks` lists each check the worker ran, with its command and exit
  code. `completed` needs at least one check that exited 0.
- A reviewer's report may add a `review` with a verdict and the commit
  it reviewed.

`hub report` refuses a bad header, names the field, and saves nothing.
A report with no header is saved as plain text, as before.

When the command runs in a linked worktree, `hub` also asks git for the
files that differ from the default branch and for the tree hash of
`HEAD`, and notes whether the worktree has uncommitted changes. It
saves these in the event. The header cannot set them.

## Why it exists

A report was free text. To learn whether work passed, a reader had to
read prose, and the prose was the worker's own account of its work. Code
could not tell a finished report from a question or a blocker, and it
could not tell which files the work touched.

Splitting the record in two fixes this. The worker states its result in
a header that code can check. Fixed code, not the worker, records what
changed.

## The idea it follows

Some software factories end a task with a small structured report
that has one of a few fixed statuses. Fixed code, not the model,
records what changed. The report header follows the same idea.

Such a factory keeps one report per task in one project. `hub`
reports come from many sessions across many projects, so `hub` keeps
each as an event in a run's log.

## Why `hub` needs it

A factory that runs without the user watching must not rely on a
model's word that its work passed. Later checks that compare tree
hashes, and boards that show a card's status, need a record they can
read and trust. A report result is that record.
