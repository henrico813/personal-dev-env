# AI Config Source Tree

This directory is the neutral repo-managed source for PDE AI tooling.

- `AGENTS.md` holds shared workflow defaults.
- `evals/` holds manual AI workflow checks.
- [docs/](docs/README.md) holds pages on the skills, such as the generated
  skills page.
- `skills/` holds shared Agent Skills-format guidance, including the shared
  workflow skills.
- `opencode/` holds OpenCode agents and commands.
- `pi/agent/` holds Pi settings and any Pi-specific resources.

The [skills page](docs/reference/skills.md) lists every skill, with its
summary, whether it is a workflow skill and which `AGENTS.md` names it. A
script in the `pde-repo` skill writes that page from each `SKILL.md` and the
two `AGENTS.md` files. Skills that help only in this repository live in
`../.agents/skills/` and are not installed; the top `AGENTS.md` says when to
load them, and `pde-repo` says where a new skill's entries go. The workflow
skills install only to `~/.agents/skills/`, and the OpenCode commands load
them. Shared instructions
require skill selection after reading supplied context and before domain work.
Run `evals/skill-routing.md` after changing routing
instructions, skill descriptions, or planning workflows. Run
`evals/plan-workflows.md` after changing planning skills or commands. CI runs
`tests/test_prompt_commands.py` to check the planner command text in the
shared workflow skills, and `tests/test_skills_reference.py` to check that the
skills page is up to date. Run them locally with `cd ai && uv run pytest`.

`pde-installer install full` installs planner, `codex`, `opencode`,
`opencode-inline-shim`, `pi`, `vibe`, and `skill-lessons`, then installs every
file under `skills/` that Git tracks to `~/.agents/skills/`, including the
shared workflow skills. Those copies replace any `## Lessons` section with the
empty one from `skills/`, so the installer then runs `skill-lessons render` to
restore saved lessons. A failed render prints a warning and leaves the install
in place. `install client` installs only the `obsidian-zettel`,
`obsidian-daily-note`, `daily-shutdown`, `plain-direct-english`,
`behavior-focused-testing`, `delegate`, `model-routing`, `skill-fix`
and `status-updates` skills, the
`skill-lessons` tool and its render
step, the `skill-fix` tool, and the OpenCode config
without the plan and design commands or the plan reviewer agents. It removes
those files and full's other skills if a full install left them. The installer
also syncs `opencode/` and `pi/agent/` into their managed config homes. Pi
extension packages referenced from `pi/agent/settings.json` remain unmanaged by
the installer. The installer does pin one Pi extension that settings.json does
not list, the Claude bridge `pi-claude-bridge`. A full install sets
`~/.pi/agent/claude-bridge.json`, and Pi loads the bridge only when started
with `pi -e ~/.local/share/pde/npm/node_modules/pi-claude-bridge`.
Vibe relies on provider env vars or `~/.pi/agent/auth.json`
rather than managed config under `ai/`. The installer copies the shared
`AGENTS.md` into each harness config, backs up managed paths it replaces, and
backs up `opencode.json` only when the permission merge changes it.

The shared rules tell agents to save no memories. A full install also sets
`autoMemoryEnabled` to false in `~/.claude/settings.json`, and drops a hook
whose event, matcher, `if` filter and command repeat an earlier hook's. Claude
sessions started from OpenCode read that file too. The bridge's Claude Code
runs the hooks in that file as well, so a Pi turn on a bridge model can send
two Moshi alerts, one from Pi and one from Claude Code. The chezmoi modifier
`modify_opencode.json` removes `opencode-mem` from the OpenCode plugin list.
Agents turn corrections into skill lessons or `AGENTS.md` rules instead of
memories.
