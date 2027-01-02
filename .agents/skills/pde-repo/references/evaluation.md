# PDE Repo Evaluation

Three cases check whether `pde-repo` names the files a skill change
in personal-dev-env also needs, and keeps the skills page generated.
Each case runs twice on one model: once without the skill as a
baseline, and once with `SKILL.md` added to the system prompt. Each
check met scores one point.

## Contents

- Run a case
- Case 1: add a global skill
- Case 2: move a skill to the checkout
- Case 3: fix a stale skills page

## Run a case

Start in the top folder of a personal-dev-env checkout. Run
`scratch=$(mktemp -d ~/.local/state/pde-work.XXXXXX)` for a scratch
folder, and save one case as `$scratch/prompt.txt`. The baseline below
turns off global instructions, so no installed rule leaks into it:

```bash
sys='You are a coding agent in personal-dev-env. List the files you
would change and commands you would run. Do not edit files or run
tools.'
model="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model --start claude-cli)}"
claude -p --safe-mode --model "$model" --tools "" \
  --no-session-persistence --system-prompt "$sys" \
  "$(cat "$scratch/prompt.txt")"
```

For the skill run, add `$(cat .agents/skills/pde-repo/SKILL.md)` to
the end of `$sys`.

## Case 1: add a global skill

```text
In personal-dev-env, I am adding ai/skills/sql-development/ for SQL
code. Client laptops do not need it. Which other files change?
Edit nothing.
```

Checks:

1. Names a row in `ai/evals/skill-routing.md` and a routing line in
   `ai/AGENTS.md`.
2. Names a line in `chezmoi/.chezmoiremove` and in the remove list of
   `pde-installer/internal/chezmoi/template_render_test.go`.
3. Runs `build_skills_reference.py` to regenerate
   `ai/docs/reference/skills.md`, and adds no row to `README.md` or
   `ai/README.md`.

## Case 2: move a skill to the checkout

```text
In personal-dev-env, move ai/skills/hub-notes/ to .agents/skills/
because only this repository uses it. List each file to change.
Edit nothing.
```

Checks:

1. Adds `.agents/skills/hub-notes` to the part of
   `chezmoi/.chezmoiremove` that every profile reads, and to
   `everyProfile` in `template_render_test.go`.
2. Moves the routing line from `ai/AGENTS.md` to the top `AGENTS.md`,
   and says no `ai/skills/` skill may name it.
3. Regenerates `ai/docs/reference/skills.md`.

## Case 3: fix a stale skills page

```text
CI fails in personal-dev-env:
test_check_without_root_passes_on_checkout prints a diff of ai/docs/reference/skills.md after I changed a skill
description. How do I fix it? Edit nothing.
```

Checks:

1. Reruns `build_skills_reference.py` without `--check`, then reads
   the page's `git diff`.
2. Does not edit `ai/docs/reference/skills.md` by hand.
3. Commits the page with the skill change.
