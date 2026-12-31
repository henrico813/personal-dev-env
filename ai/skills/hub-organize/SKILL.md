---
name: hub-organize
description: Guides planning, making and reviewing changes that add,
  move or rename a file, folder, command or capability in
  personal-dev-env's hub/, and fixes to tests/layers.rs failures. Use
  when hub/ work adds a file or command, moves code between folders or
  layers, or renames one. Do not use it only to locate hub/ files;
  hub-map owns that. Do not use it to change what existing hub/ code
  does in place; hub-change owns that. Do not use it to run hub
  commands in a session; herdr-hub owns that. Load tool-names beside
  it before naming a new command.
metadata:
  scope: personal
---

# Hub Organize

Adding, moving or renaming files, folders, commands or capabilities in
personal-dev-env's `hub/` can break the layer rules in "Where code
lives" in `hub/AGENTS.md`, or make a
`cargo test <capability>::<command>::` filter match other modules.
Hub words such as capability, work file and drift test are defined in
`hub/docs/reference/dictionary.md`. This skill keeps commands, work
files and tests in line with `hub/AGENTS.md` and `hub/tests/layers.rs`.
Paths here start at the checkout root.

## Inputs

- A personal-dev-env checkout with `hub/`, and the added, moved or
  renamed file, folder, command or capability, or the
  `hub/tests/layers.rs` failure, to plan, apply or review.

## Place, wire or move hub files

When you only plan or review the change, check it against
`hub/AGENTS.md` and report. Edit nothing and run no `make docs`,
which rewrites tracked pages.

1. Read `hub/AGENTS.md` for the capability list, layer rules, command
   wiring, work file naming, summary limit and `hub/tests/hub/` layout.
   Load the `hub-map` skill to locate existing files, the `tool-names`
   skill before choosing a new command name, and `rust-development`,
   `behavior-focused-testing` and `code-documentation` when editing
   Rust code, tests or comments.
2. Pick the capability folder, `hub/src/shared/` or
   `hub/src/external/` for the code, as "Where code lives" in
   `hub/AGENTS.md` says. Add a new capability folder only when the
   work fits none of the existing ones and the user approves it,
   following "Add a command or capability" in `hub/AGENTS.md`.
3. For a new command, separate flag parsing from work and wire every
   entry point listed under "Add a command or capability" in
   `hub/AGENTS.md`.
4. Name each work file and start every new `.rs` file under `hub/src/`
   with a `//!` summary following "Name a work file and summarize each
   file" in `hub/AGENTS.md`.
5. Place behavior tests at the matching path under `hub/tests/hub/` as
   "Where tests go" in `hub/AGENTS.md` says, and register each new
   module in its neighboring `mod.rs`. Use `git mv` for moved files so
   history stays intact.
6. Run `cargo test --test layers` inside `hub/`. Fix each failure as
   the layer rules in "Where code lives" in `hub/AGENTS.md` say.
7. Update `hub/AGENTS.md` wherever the move or rename makes a path,
   file or test target it names false, not only when a capability
   folder changes.
8. Run `make docs` inside `hub/`. Commit the pages it rewrites, which
   "Where docs live" in `hub/AGENTS.md` lists, since the drift tests
   fail otherwise.
   Then run `make check` inside `hub/`.

## Guardrails

- Never add an exception, allowlist or skip to `hub/tests/layers.rs`
  to silence a layer or naming failure.
- Follow the one-way layer rules in "Where code lives" in
  `hub/AGENTS.md`.

## When a tool is missing

- Without `make` or `cargo`, follow "Check a change" in
  `hub/AGENTS.md`, and name the missing tool in your report.

## Final checks

- Code sits in the right capability or layer folder per
  `hub/AGENTS.md`, and any new capability folder has user approval.
- A new command is wired at every entry point listed under "Add a
  command or capability" in `hub/AGENTS.md`, and its `///` help
  lists what it prints and its exit codes.
- Work file names and `//!` summaries follow "Name a work file and
  summarize each file" in `hub/AGENTS.md`.
- Behavior tests sit at the matching path under `hub/tests/hub/`.
- `hub/AGENTS.md` names no path, file or test target that the change
  moved or renamed away.
- `cargo test --test layers`, `make docs` and `make check` all passed
  with no exception added to `hub/tests/layers.rs`.
- The pages that `make docs` rewrote are committed with the change.

## References

- [Evaluation cases](references/evaluation.md): read only when testing
  or revising this skill.

## Remembering corrections

When the user corrects how you organize or move hub code, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name `hub-organize`,
and offer once to fix the skill's text.
