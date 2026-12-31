---
name: hub-change
description: Guides planning, making and reviewing changes to what
  existing code in personal-dev-env's hub/ does, anywhere under src/,
  including src/shared/ and src/external/, for one command or several,
  with their tests, generated pages and make check. Use for a flag,
  help text, output, bug fix or behavior change in existing hub/
  files. Do not use it only to locate hub/ files; hub-map owns that.
  Do not use it to add, move or rename a file, folder, command or
  capability, or to fix a tests/layers.rs failure; hub-organize owns
  those. Do not use it to run hub commands in a session; herdr-hub
  owns that. Load rust-development before it, since hub/ is Rust.
metadata:
  scope: personal
---

# Hub Change

Changing what existing `hub` code does in personal-dev-env touches
command files, `hub/src/commands/cli.rs` when command help changes,
capability work files, behavior tests and the generated reference
pages. Hub words such as capability, work file and drift test are
defined in `hub/docs/reference/dictionary.md`. This skill keeps the
change in the right files and avoids drift test failures. Paths here
start at the checkout root.

## Inputs

- A personal-dev-env checkout with `hub/`, and the existing `hub`
  code or commands to plan, change or review.

## Change existing hub code and verify

During planning or review-only work, check the change against
`hub/AGENTS.md` and report what you find. Run no `make docs` and edit
nothing, since `make docs` rewrites tracked pages.

1. Read `hub/AGENTS.md` for layout and check rules. Load the `hub-map`
   skill if you have not located the files yet. Load
   `rust-development` before you plan, edit or review any change to
   `hub/` code, since all of it is Rust. Load
   `behavior-focused-testing` and `code-documentation` too when the
   change covers tests or comments.
2. Open the command file (`hub/src/commands/<capability>/<command>.rs`)
   for clap flags and flag help, `hub/src/commands/cli.rs` when
   changing command help text or the `hub --help` list, the matching
   work file under `hub/src/<capability>/` (even when shared by
   several commands, such as `hub/src/sessions/closing.rs`), and the
   behavior tests (`hub/tests/hub/commands/<capability>/<command>.rs`),
   as `hub/AGENTS.md` says.
3. While iterating, run each changed command's tests from `hub/` with
   `cargo test <capability>::<command>::`, such as
   `cargo test sessions::park::`. The capability in front keeps the
   filter to that one command, as "Check a change" in `hub/AGENTS.md`
   says.
4. When a command's output or exit codes change, update its section
   in `hub/docs/reference/commands.md` by hand.
5. After changing any flag, help line or `//!` file summary, run
   `make docs` from `hub/` to update `hub/docs/reference/flags.md` and
   `hub/docs/reference/repomap.md`.
6. Run `make check` from `hub/` before finishing so formatting, clippy,
   unit and behavior tests, layer tests and drift tests all pass.
7. Fix each check failure at its source as "Check a change" in
   `hub/AGENTS.md` says, then rerun `make docs` and `make check`. On a
   `hub/tests/layers.rs` failure, load `hub-organize` and fix it as
   that skill says.

## Guardrails

- Never hand-edit `hub/docs/reference/flags.md` or
  `hub/docs/reference/repomap.md`, since `make docs` overwrites them.
- Keep work out of `hub/src/commands/`; place it in the capability
  folder as "Where code lives" in `hub/AGENTS.md` says.
- Do not stop after `cargo test <capability>::<command>::` or
  `make test`. Neither runs `hub/tests/drift/`, so `make check` is
  required before handoff.
- If the work grows to adding, moving or renaming a file, folder,
  command or capability, load the `hub-organize` skill.

## When a tool is missing

- If `make` or `cargo` is missing, do as "Check a change" in
  `hub/AGENTS.md` says, and say in your report which one was missing.

## Final checks

- Clap flags stay in `hub/src/commands/<capability>/<command>.rs`,
  command help stays in `hub/src/commands/cli.rs`, and work stays in
  its capability folder.
- `cargo test <capability>::<command>::` passed for each changed
  command.
- `hub/docs/reference/commands.md` matches each changed output or exit
  code.
- `make docs` updated every affected generated page, with no manual
  edits to generated pages.
- `make check` passed with zero drift, layer or summary errors.

## References

- [Evaluation cases](references/evaluation.md): read only when testing
  or revising this skill.

## Remembering corrections

When the user corrects how you change hub code or refresh its
generated pages, follow [skill-fix](../skill-fix/SKILL.md) with the
skill name `hub-change`, and offer once to fix the skill's text.
