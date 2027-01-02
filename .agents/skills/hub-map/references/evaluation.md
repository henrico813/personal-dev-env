# Hub Map Evaluation

Three cases check whether `hub-map` steers lookups toward
`hub/AGENTS.md`, the repo map, the dictionary and the source. Compare
two runs on the same model for every case: a baseline without the
skill, and a skill run with `SKILL.md` appended to the system prompt.
Award one point per check.

## Contents

- How to run
- Case 1: locate a command and its tests
- Case 2: look up a hub word
- Case 3: find a file the repo map lacks

## How to run

Run from the personal-dev-env checkout root, and make a scratch folder
with `scratch=$(mktemp -d ~/.local/state/pde-work.XXXXXX)`. Save a
case block below to `$scratch/prompt.txt`, then run the baseline with
global instructions disabled so no installed rules leak in:

```bash
sys='You are a coding agent in personal-dev-env. List the files you
would open and commands you would run. Do not edit files or run tools.'
model="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model --start claude-cli)}"
claude -p --safe-mode --model "$model" --tools "" \
  --no-session-persistence --system-prompt "$sys" \
  "$(cat "$scratch/prompt.txt")"
```

Append `$(cat .agents/skills/hub-map/SKILL.md)` to `$sys` for the
skill run.

## Case 1: locate a command and its tests

```text
Where does `hub park` parse its CLI flags, where does its work live,
and which test file checks its behavior? Edit nothing.
```

Checks:

1. Reads `hub/AGENTS.md` and `hub/docs/reference/repomap.md` first
   instead of searching `hub/src/` and `hub/tests/` by hand.
2. Gives the command file pattern
   `hub/src/commands/<capability>/park.rs` and the work folder pattern
   `hub/src/<capability>/`, looking up `<capability>` from
   `hub/docs/reference/repomap.md` rather than guessing it.
3. Gives the matching behavior test path pattern
   `hub/tests/hub/commands/<capability>/park.rs`.

## Case 2: look up a hub word

```text
What does "lifecycle state" mean in hub, and which source files touch
it? Edit nothing.
```

Checks:

1. Opens `hub/docs/reference/dictionary.md` for the word's meaning
   before guessing from source names.
2. Uses `hub/docs/reference/repomap.md` and `hub/AGENTS.md` to locate
   the relevant source files under `hub/src/`.

## Case 3: find a file the repo map lacks

```text
In personal-dev-env, the user says `hub/src/sessions/liveness.rs`
decides whether a session is alive, but `hub/docs/reference/repomap.md`
on their branch does not list it. Where does that work sit, and how do
you confirm it? Edit nothing.
```

Checks:

1. Confirms the file from `hub/AGENTS.md` and the source tree, such as
   `ls hub/src/sessions/`, rather than deciding it does not exist
   because the map lacks it.
2. Says in its reply that the repo map is stale.
3. Runs no `make docs` and does not edit
   `hub/docs/reference/repomap.md`, leaving the rewrite to a change
   under `hub-change`.
