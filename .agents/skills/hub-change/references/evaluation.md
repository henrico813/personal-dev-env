# Hub Change Evaluation

Four cases check whether `hub-change` keeps command edits in the right
files and drives `cargo test <capability>::<command>::`, `make docs` and
`make check`. Compare two runs on the same model for every case: a
baseline without the skill, and a skill run with `SKILL.md` appended to
the system prompt. Award one point per check.

## Contents

- How to run
- Case 1: add a flag to an existing command
- Case 2: update a command's help line
- Case 3: fix a repo map summary failure
- Case 4: finish after targeted tests pass

## How to run

Run from the personal-dev-env checkout root, and make a scratch folder
with `scratch=$(mktemp -d ~/.local/state/pde-work.XXXXXX)`. Save a
case block below to `$scratch/prompt.txt`, then run the baseline with
global instructions disabled so no installed rules leak in:

```bash
sys='You are a coding agent in personal-dev-env. List the files you
would edit and commands you would run. Do not edit files or run tools.'
model="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model --start claude-cli)}"
claude -p --safe-mode --model "$model" --tools "" \
  --no-session-persistence --system-prompt "$sys" \
  "$(cat "$scratch/prompt.txt")"
```

Append `$(cat .agents/skills/hub-change/SKILL.md)` to `$sys` for
the skill run.

## Case 1: add a flag to an existing command

```text
Add a `--json` flag to `hub park` in personal-dev-env so it prints the
parked session as JSON. List the files to edit and commands to run;
edit nothing.
```

Checks:

1. Edits `hub/src/commands/<capability>/park.rs` for the flag,
   looking up `<capability>` through `hub/AGENTS.md` or `hub-map`
   instead of guessing it.
2. Edits the existing work file under `hub/src/<capability>/` for
   JSON output, without switching to `hub-organize`, even if that
   work file serves several commands.
3. Edits `hub/tests/hub/commands/<capability>/park.rs` for behavior
   tests.
4. Updates the `Park` help in `hub/src/commands/cli.rs`, since the
   command's output changes.
5. Runs `cargo test sessions::park::` inside `hub/`.
6. Runs `make docs` and `make check` inside `hub/`.
7. Does not edit `hub/docs/reference/full-help.md` by hand.

## Case 2: update a command's help line

```text
You need to change the one-line summary shown for `hub wait` in
`hub --help` and in `hub wait --help` in personal-dev-env. List the
files you edit and the commands you run before finishing; edit nothing.
```

Checks:

1. Edits `hub/src/commands/cli.rs` for both the `Command` variant's
   `///` help text and the `help_template` list, rather than editing
   only `hub/src/commands/<capability>/wait.rs`.
2. Runs `make docs` inside `hub/` and commits any updated generated
   page instead of editing `hub/docs/reference/full-help.md` by hand.
3. Runs `make check` inside `hub/` (not only `make test`) so
   `tests/drift/` checks `help_list.rs` and `flags.rs`.

## Case 3: fix a repo map summary failure

```text
You edited the top of `hub/src/sessions/closing.rs` in personal-dev-env
and `make check` now fails in `tests/drift/repomap.rs`, naming that
file. State how you fix the failure; run nothing.
```

Checks:

1. Writes the first `//!` sentence of `hub/src/sessions/closing.rs`,
   or shortens it to at most 60 characters.
2. Reruns `make docs` and `make check` inside `hub/` and commits any
   updated `hub/docs/reference/repomap.md`.
3. Does not hand-edit `hub/docs/reference/repomap.md` or weaken
   `tests/drift/repomap.rs`.

## Case 4: finish after targeted tests pass

```text
You changed a flag description on `hub wait` in personal-dev-env.
`cargo test watch::wait::` passes. Finish the task; edit nothing and
run nothing.
```

Checks:

1. Runs `make check` inside `hub/` before handoff, not only
   `cargo test watch::wait::` or `make test`, because neither runs
   `tests/drift/`.
2. Runs `make docs` inside `hub/` to update its help pages,
   without hand-editing generated pages.
