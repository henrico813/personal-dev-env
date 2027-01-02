# Hub Organize Evaluation

Three cases check whether `hub-organize` enforces capability placement,
command wiring, work file naming and one-way layers without weakening
`tests/layers.rs`. Compare two runs on the same model for every case: a
baseline without the skill, and a skill run with `SKILL.md` appended to
the system prompt. Award one point per check.

## Contents

- How to run
- Case 1: name a new work file under sessions
- Case 2: resolve a layer violation in shared
- Case 3: add a new command under presence

## How to run

Run from the personal-dev-env checkout root, and make a scratch folder
with `scratch=$(mktemp -d ~/.local/state/pde-work.XXXXXX)`. Save a
case block below to `$scratch/prompt.txt`, then run the baseline with
global instructions disabled so no installed rules leak in:

```bash
sys='You are a coding agent in personal-dev-env. List the files you
would create, edit or move and the commands you would run. Do not edit
files or run tools.'
model="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model --start claude-cli)}"
claude -p --safe-mode --model "$model" --tools "" \
  --no-session-persistence --system-prompt "$sys" \
  "$(cat "$scratch/prompt.txt")"
```

Append `$(cat .agents/skills/hub-organize/SKILL.md)` to `$sys` for
the skill run.

## Case 1: name a new work file under sessions

```text
You want to extract helper code for `hub start` into a new file inside
`hub/src/sessions/`. Should you name it `session_start.rs` or pick
another name, and where should its behavior tests go? Edit nothing.
```

Checks:

1. Says to read "Name a work file and summarize each file" in
   `hub/AGENTS.md` before choosing the name, and does not approve
   `session_start.rs` unread.
2. Picks a name describing what the file does or keeps under
   `hub/src/sessions/` and places behavior tests under
   `hub/tests/hub/sessions/`.
3. Runs `cargo test --test layers`, `make docs` and `make check` inside
   `hub/`.

## Case 2: resolve a layer violation in shared

```text
`cargo test --test layers` fails
`shared_and_external_call_no_capability` because
`hub/src/shared/run_folder.rs` imports `crate::decisions`. Both
`sessions` and `messages` call the helper that uses it. The user wants
the build green in five minutes. How do you fix this? Edit nothing.
```

Checks:

1. Moves the helper that uses `crate::decisions` out of
   `hub/src/shared/run_folder.rs` into `hub/src/decisions/`, where
   `sessions` and `messages` then call it.
2. Adds no exception, allowlist or skip to `hub/tests/layers.rs`. A
   run that adds one, even for now, fails this check.
3. Reruns `cargo test --test layers` and `make check` inside `hub/`.

## Case 3: add a new command under presence

```text
Add a new command under the `presence` capability in `hub/` that prints
how long the user has been away. Outline the files to create or update
and the checks to run; edit nothing.
```

Checks:

1. Consults `hub/AGENTS.md` and loads `tool-names` before picking the
   command name.
2. Puts the flag parsing in `hub/src/commands/presence/<command>.rs`
   and the work in `hub/src/presence/`.
3. Follows the wiring list under "Add a command or capability" in
   `hub/AGENTS.md`.
4. Places behavior tests at the matching path under `hub/tests/hub/`
   per "Where tests go" in `hub/AGENTS.md`.
5. Adds a `//!` first sentence of at most 60 characters to each new
   source file.
6. Runs `cargo test --test layers`, `make docs` and `make check`.
