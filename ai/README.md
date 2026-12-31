# AI Config Source Tree

This directory is the neutral repo-managed source for PDE AI tooling.

- `AGENTS.md` holds shared workflow defaults.
- `evals/` holds manual AI workflow checks.
- `skills/` holds shared Agent Skills-format guidance, including the shared
  workflow skills.
- `opencode/` holds OpenCode agents and commands.
- `pi/agent/` holds Pi settings and any Pi-specific resources.

Shared skills include `git-messages` for commit and PR text, `pull-request` for PR procedure, `behavior-focused-testing` for automated tests,
`screen-check` for checking a changed terminal screen at phone size,
`code-documentation` for proportional source explanations,
`tool-names` for naming new commands, scripts and programs,
`comment-review` for putting code comments in front of the user,
`plain-direct-english` for clear sentences in comments and docs,
`status-updates` for status updates, recaps and questions a new reader follows,
`skill-fix` for writing the user's corrections into a skill's text,
`skill-lessons` for following lessons saved before skill fixes,
`skill-development` for writing and reviewing skills,
`session-review` for reviewing a session's token use, skill fixes and
local model jobs, or a whole day's cost,
`model-routing` for which model runs each agent job,
`go-development`
for Go code, `hub-map` for locating commands, work files, tests and docs in `hub/`,
`hub-change` for planning, making or reviewing changes to what existing `hub` code
does,
`hub-organize` for adding, moving or renaming a `hub` file, folder, command or
capability within layer rules,
`obsidian-zettel` for template-aligned vault notes,
`obsidian-daily-note` for approved sections in today's daily note,
`card-writing` for writing and reviewing the kanban cards the
`card` command keeps,
`nix-development` for Nix code,
`python-development` for Python code, `rust-development` for Rust code,
`terraform-development` for Terraform and OpenTofu code,
`typescript-development` for JavaScript and TypeScript code,
and `ci-development` for CI workflow files and the scripts CI runs.
Shared workflow skills include `create-plan` for implementation proposals,
`review-plan` for reviewing plans, PRs, commits, and diffs,
`implement-plan` for plan execution,
`cleanup-plan` for plan teardown, `design-doc` for design documents,
`research-codebase` for as-is codebase research, `delegate` for
handing a task to an agent and reviewing it, `herdr-handoff` for
handing work to a new session in a new Herdr workspace, `herdr-hub`
for the session that coordinates other Herdr sessions,
`auto-run` for working an approved list of cards and roadmaps to
pull requests without the user, `tech-debt` for finding, ranking
and cutting the tech debt that cost past work the most,
`conclude-session` for closing
out a session after one
pick from the user, and `daily-shutdown` for the midday draft and
end-of-day shutdown;
they
install only to
`~/.agents/skills/`, and the OpenCode commands load them. Shared instructions
require skill selection after reading supplied context and before domain work.
Run `evals/skill-routing.md` after changing routing
instructions, skill descriptions, or planning workflows. Run
`evals/plan-workflows.md` after changing planning skills or commands. CI runs
`tests/test_prompt_commands.py` to check the planner command text in the
shared workflow skills. Run it locally with `cd ai && uv run pytest`.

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
