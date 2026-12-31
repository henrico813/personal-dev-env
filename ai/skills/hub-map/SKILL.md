---
name: hub-map
description: Finds where commands, capabilities, types, tests and docs
  live in personal-dev-env's hub/ crate without searching src/ and
  tests/ by hand. Use when locating hub/ code, tests or docs,
  including beside research-codebase when researching hub/. The
  hub-change and hub-organize skills load it to find files. Do not use
  it to write codebase research; research-codebase owns that. Do not
  use it to change hub/ code; hub-change and hub-organize own edits.
  Do not use it to run hub commands in a session; herdr-hub owns that.
metadata:
  scope: personal
---

# Hub Map

A session that starts at the repository root never reads
`hub/AGENTS.md`, so it misses the hub layout rules and searches
`hub/src/` and `hub/tests/` by hand. This skill finds source, test
and doc paths in personal-dev-env's `hub/` through `hub/AGENTS.md`
and the repo map, `hub/docs/reference/repomap.md`. Paths here start
at the checkout root. Hub words such as capability and work file are
defined in `hub/docs/reference/dictionary.md`.

## Inputs

- A checkout of personal-dev-env (where `hub/` holds the Rust `hub`
  crate).
- The `hub` command, behavior, type or question to locate under
  `hub/`.

## Locate hub code, tests and docs

1. Read `hub/AGENTS.md` first for the layout rules, the capability
   folders and where `hub/tests/` and `hub/docs/` live.
2. Read `hub/docs/reference/repomap.md` to match the task to a
   capability folder, command file
   (`hub/src/commands/<capability>/<command>.rs`) and work file
   (`hub/src/<capability>/<work file>.rs`) by their one-line
   summaries, instead of searching `hub/src/` by hand.
3. When a hub word, such as run folder or lifecycle state, is unclear,
   read `hub/docs/reference/dictionary.md` before guessing its meaning.
4. Open the command file (and `hub/src/commands/cli.rs` for command
   help text) and follow its call into its capability work file. Go
   straight to the matching path under `hub/tests/hub/`
   (`hub/tests/hub/commands/<capability>/<command>.rs` or
   `hub/tests/hub/<capability>/<work file>.rs`) for behavior tests.
5. To inspect a Rust type's fields, methods or module docs, run
   `cargo doc --no-deps` in `hub/` as its row in "Check a change" in
   `hub/AGENTS.md` says, rather than searching for a hand-written API
   doc.

## Output format

Report the exact paths found: command file, work file, behavior test
and any doc page. Do not paste the repo map into your reply.

## Guardrails

- Point to `hub/AGENTS.md` and `hub/docs/reference/repomap.md` instead
  of copying their tables or tree into a reply or another skill.
- This skill only says where hub code lives; load `research-codebase`
  beside it to write codebase research.
- Finding work done under `hub-map` alone edits no files. The
  `hub-change` and `hub-organize` skills own edits, including when
  they load `hub-map` to find files.

## When a tool is missing

- If `hub/docs/reference/repomap.md` is missing, or lacks a file the
  task names, find the files through `hub/AGENTS.md` and the source,
  and say in your reply that the map is stale. The `hub-change` and
  `hub-organize` skills say when to rewrite the map with `make docs`.

## Final checks

- Located code through `hub/AGENTS.md` and
  `hub/docs/reference/repomap.md` instead of searching `hub/src/` by
  hand.
- Checked `hub/docs/reference/dictionary.md` for unfamiliar hub words.
- Reported exact paths under `hub/src/` and `hub/tests/hub/`.

## References

- [Evaluation cases](references/evaluation.md): read only when testing
  or revising this skill.

## Remembering corrections

When the user corrects how you locate hub code, tests or docs, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name `hub-map`, and
offer once to fix the skill's text.
