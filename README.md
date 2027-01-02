# Personal Dev Environment

Shell, editor, and AI tooling configuration. **`pde-installer`** installs
machine, config, Obsidian, and AI tooling.

## PDE Quick Start

Build the installer from an existing repository checkout, then reconcile the
pinned environment:

```bash
mkdir -p ~/.local/bin
go build -C pde-installer -o ~/.local/bin/pde-installer .
export PATH="$HOME/.local/bin:$PATH"
pde-installer install terminal
```

Building the installer needs Go 1.21 or newer, for example from
`sudo apt install golang-go` on Ubuntu 24.04.

`terminal` is for headless server VMs, `client` for a laptop that edits files
and shows Herdr sessions from other machines, with nothing compiled by the
installer, and `full` for development machines. A fresh installation must choose
`terminal`, `client`, or `full`; the installer saves that selection in
`~/.config/pde/config.json`. Later bare `install` runs reuse the saved
selection, including the inferred full selection for legacy installer state. A
successful explicit selection switches future installs. A pre-commit failure
preserves the prior selection. Switching from full to terminal stops reconciling
full-only artifacts but does not uninstall them.

The independent `--color-profile` setting accepts `tokyo-night`,
`everforest-dark`, or `gruvbox-dark`. It defaults to Tokyo Night, is saved per
machine, and coordinates terminal, tmux, shell, and client or full Neovim and
OpenCode configuration included by the selected component profile.

`install` does not clone or update the repository. Run it from anywhere
inside the checkout, pass `--repo-root /path/to/personal-dev-env`, or set
`PDE_REPO_ROOT`.

The installer's main commands are:

```bash
pde-installer install
pde-installer doctor
pde-installer list
pde-installer update
```

- `install [terminal|client|full]` reconciles tools and managed home
  configuration in dependency order. A fresh installation requires an explicit
  selection; later bare installs reuse saved or legacy selection.
- `doctor` validates host prerequisites, pins, and managed paths for the saved
  profile (or full on a fresh `HOME`).
- `list` reports ownership and installed status for the saved profile (or full
  on a fresh `HOME`).
- `update` fast-forwards a checkout on `main` with no changes to tracked files
  to the newest `main`, then installs it.
Run `pde-installer install --help` before maintaining an existing installation.
See the
[command reference](pde-installer/docs/reference/commands.md) for details.

Mutating commands reject UID 0. The installer uses `sudo apt-get` for missing
Ubuntu dependencies, and `sudo usermod` to make zsh your login shell when it is
not. Other managed files stay below `HOME`. Use `--dry-run` to preview ordered
work without making changes.

The installer saves which checkout it installed from in
`~/.config/pde/config.json`. To tell Neovim and nobs where your Obsidian
vaults are, run `nobs vault set NAME PATH` once for each vault, for
example `nobs vault set main ~/Documents/main-vault`.

See [`pde-installer/README.md`](./pde-installer/README.md) for installer details.

## AI Tools Quick Start

```bash
pde-installer install full
```

The full install includes the AI tooling. It installs planner, Codex,
OpenCode, the OpenCode inline shim, Pi, Moshi Hook, Herdr, nobs, and
Vibe binaries plus repo-managed AI config.

## AI Source Tree

- `ai/AGENTS.md` is the shared workflow default file.
- `ai/skills/` holds shared Agent Skills-format guidance, including the shared
  workflow skills.
- `ai/opencode/` holds OpenCode agents and commands.
- `ai/pi/agent/` holds Pi settings and package resources.
- `pde/AGENTS.md` holds repo-local PDE notes.
- `nvim-plugins/` holds custom Neovim plugins that also install outside PDE.

## Installed Layout

| Tool | Config source | Install target | Invocation style |
|------|--------------|----------------|-----------------|
| planner | `planner/` | `~/.local/bin/planner` | Shared plan CLI |
| Vibe | `vibe/` | `~/.local/bin/vibe` | Worktree-backed execution harness |
| Create plan | `ai/skills/create-plan/` | `~/.agents/skills/create-plan/` | Shared workflow skill for implementation proposals with exact code diffs |
| Review plan | `ai/skills/review-plan/` | `~/.agents/skills/review-plan/` | Shared workflow skill for reviewing plans and code changes |
| Implement plan | `ai/skills/implement-plan/` | `~/.agents/skills/implement-plan/` | Shared workflow skill for stepwise plan execution |
| Cleanup plan | `ai/skills/cleanup-plan/` | `~/.agents/skills/cleanup-plan/` | Shared workflow skill for plan teardown |
| Design doc | `ai/skills/design-doc/` | `~/.agents/skills/design-doc/` | Shared workflow skill for technical design documents |
| Research codebase | `ai/skills/research-codebase/` | `~/.agents/skills/research-codebase/` | Shared workflow skill for as-is codebase research |
| Delegate | `ai/skills/delegate/` | `~/.agents/skills/delegate/` | Shared workflow skill for handing a task to an agent and reviewing it |
| Herdr handoff | `ai/skills/herdr-handoff/` | `~/.agents/skills/herdr-handoff/` | Shared workflow skill for handing work to a new session in a new Herdr workspace |
| Herdr hub | `ai/skills/herdr-hub/` | `~/.agents/skills/herdr-hub/` | Shared workflow skill for the session that coordinates other Herdr sessions |
| Auto run | `ai/skills/auto-run/` | `~/.agents/skills/auto-run/` | Shared workflow skill for working an approved list of cards and roadmaps to pull requests without the user |
| Session review | `ai/skills/session-review/` | `~/.agents/skills/session-review/` | Shared workflow skill for reviewing a session's token use, list-price cost, lessons and local model jobs, and a day review of a whole day's cost |
| Tech debt | `ai/skills/tech-debt/` | `~/.agents/skills/tech-debt/` | Shared workflow skill for finding the tech debt that cost past work the most, ranking it and proposing small cuts as pull requests |
| Conclude session | `ai/skills/conclude-session/` | `~/.agents/skills/conclude-session/` | Shared workflow skill for closing out a session after one pick from the user |
| Daily shutdown | `ai/skills/daily-shutdown/` | `~/.agents/skills/daily-shutdown/` | Shared workflow skill for the end-of-day shutdown: drafts tomorrow's tasks and the day's lessons, then adds the approved blocks to the daily note; a midday run drafts only |
| Behavior-focused testing | `ai/skills/behavior-focused-testing/` | `~/.agents/skills/behavior-focused-testing/` | Shared test-writing guidance |
| Screen check | `ai/skills/screen-check/` | `~/.agents/skills/screen-check/` | Agents run a changed TUI or CLI on a hidden phone-size screen and check it |
| Model routing | `ai/skills/model-routing/` | `~/.agents/skills/model-routing/` | Shared table of job kinds and their models, the script that picks and logs each agent's model, and how local jobs are checked |
| Self-documenting code | `ai/skills/self-documenting-code/` | `~/.agents/skills/self-documenting-code/` | Proportional source and test explanations |
| Technical documentation | `ai/skills/technical-documentation/` | `~/.agents/skills/technical-documentation/` | READMEs, guides and reference pages, in the layout each repository already has |
| Tool names | `ai/skills/tool-names/` | `~/.agents/skills/tool-names/` | Names for new commands, scripts and programs in whole words, with no dash inside a name |
| Hub map | `.agents/skills/hub-map/` | Not installed; read from the checkout | Locate commands, capabilities, types, tests and docs in `hub/` |
| Hub change | `.agents/skills/hub-change/` | Not installed; read from the checkout | Plan, make or review changes to what existing `hub` code does, and run `make check` |
| Hub organize | `.agents/skills/hub-organize/` | Not installed; read from the checkout | Add, move or rename a `hub` file, folder, command or capability within layer rules |
| Plain direct English | `ai/skills/plain-direct-english/` | `~/.agents/skills/plain-direct-english/` | Clear sentences in comments, docs and other prose, and breakdowns of hard ones |
| Status updates | `ai/skills/status-updates/` | `~/.agents/skills/status-updates/` | Status updates, recaps and questions a new reader understands on a phone |
| Skill fix skill | `ai/skills/skill-fix/` | `~/.agents/skills/skill-fix/` | Writes your corrections into a skill's text as commits you review in one fix pull request per PC |
| Skill lessons skill | `ai/skills/skill-lessons/` | `~/.agents/skills/skill-lessons/` | How to follow the lessons saved in a skill's Lessons section before skill fixes |
| Skill development | `ai/skills/skill-development/` | `~/.agents/skills/skill-development/` | Writing and reviewing skills so each rule has one owner and reads plainly |
| Comment review skill | `ai/skills/comment-review/` | `~/.agents/skills/comment-review/` | Saves code comments as a review you answer one per screen |
| Go development | `ai/skills/go-development/` | `~/.agents/skills/go-development/` | Shared Go development guidance |
| Nix development | `ai/skills/nix-development/` | `~/.agents/skills/nix-development/` | Shared Nix development guidance |
| Python development | `ai/skills/python-development/` | `~/.agents/skills/python-development/` | Shared Python development guidance |
| Rust development | `ai/skills/rust-development/` | `~/.agents/skills/rust-development/` | Shared Rust development guidance |
| Terraform development | `ai/skills/terraform-development/` | `~/.agents/skills/terraform-development/` | Shared Terraform and OpenTofu development guidance |
| TypeScript development | `ai/skills/typescript-development/` | `~/.agents/skills/typescript-development/` | Shared JavaScript and TypeScript development guidance |
| CI development | `ai/skills/ci-development/` | `~/.agents/skills/ci-development/` | Shared guidance for CI workflow files, the scripts CI runs and the checks that gate a merge |
| Pull request | `ai/skills/pull-request/` | `~/.agents/skills/pull-request/` | Pull-request procedure |
| Git messages | `ai/skills/git-messages/` | `~/.agents/skills/git-messages/` | Shared commit and PR guidance |
| Obsidian Zettel | `ai/skills/obsidian-zettel/` | `~/.agents/skills/obsidian-zettel/` | Template-aligned vault note creation |
| Obsidian daily note | `ai/skills/obsidian-daily-note/` | `~/.agents/skills/obsidian-daily-note/` | Approved sections appended to today's daily note |
| Card writing | `ai/skills/card-writing/` | `~/.agents/skills/card-writing/` | Shared skill for kanban cards: writes and reviews the cards the `card` command keeps, and waits for your approval before `card new` runs |
| OpenCode | `ai/opencode/`, `chezmoi/` | `~/.config/opencode/{agents,commands,cli.json,pde-herdr-opencode,pde-usage}`, `opencode.json` permission merge | OpenCode commands, agents, synchronized TUI theme, bidirectional agent cycling (`Tab` next, `Shift+Tab` previous), vim keys in the prompt and replies (opencode-vim; ctrl+d does not quit), a Herdr pane that stays working while background subagents run, and subagent usage above the prompt, in the sidebar and on a `/usage` screen |
| Herdr layout | `chezmoi/dot_config/herdr/` | `~/.config/herdr/config.toml` (client and full) | Mobile-first agent workspace UI; Herdr is the installer-managed Herdr release |
| OpenCode Inline | `nvim-plugins/opencode-inline.nvim/` | `~/.config/nvim/pack/plugins/start/opencode-inline.nvim`, `~/.local/bin/opencode-inline-shim` | CodeCompanion inline plugin and OpenAI-compatible bridge |
| Pi | `ai/pi/agent/` | `~/.local/bin/pi`, `~/.pi/agent/` | Managed CLI plus settings |
| Moshi Hook | `pde-installer/internal/direct/` | `~/.local/bin/moshi-hook`, `~/.local/bin/moshi` | Mobile coding-agent hook daemon |
| Herdr | `pde-installer/internal/direct/` | `~/.local/bin/herdr` | Agent-aware terminal workspace |
| nobs | `pde-installer/internal/direct/` | `~/.local/bin/nobs` | Finds, reads and syncs vault notes; run `nobs vault set` once per vault |
| Change approval | `pdev/`, `chezmoi/` | `~/.local/bin/{pde-gh,pde-gh-write,pde-pr-approve,request,gh}`, `~/.local/share/pde/herdr-plugins/pde-approval/` (full only) | Agents change a registered tool, such as a pull request on GitHub, only after you approve; `request` asks for any registered tool; see the [approval docs](pdev/docs/README.md) |
| Comment review | `glimmer/`, `chezmoi/` | `~/.local/bin/glimmer`, `~/.local/share/pde/herdr-plugins/glimmer/` (full only) | Decide on an AI's Go, Python and Rust comments one per phone screen with Ctrl+b e, and keep agents from changing the ones you approved; run `glimmer help` for its commands |
| Skill lessons | `skill-lessons/` | `~/.local/bin/skill-lessons` (client and full) | Shows the lessons saved before `skill-fix` in the installed copy of a skill; see the [skill-lessons README](skill-lessons/README.md) |
| Skill fix | `skill-fix/` | `~/.local/bin/skill-fix` (client and full) | Commits a fix to a skill's text in a separate worktree, then pushes it to one fix pull request per PC |
| Hub | `hub/`, `chezmoi/` | `~/.local/bin/hub`, `~/.local/share/pde/herdr-plugins/pde-hub/` (full only) | Shows, messages, parks and tidies the Herdr sessions a hub session runs, and puts the hubs and the desk back in Herdr's agent list after a restart; see the [hub README](hub/README.md) |
| Card | `kanban/` | `~/.local/bin/card` (full only) | Keeps kanban cards as notes in the Obsidian vault; run `card --help` for its commands, or see the [card docs](kanban/docs/README.md) |
| Desktop slowdown guard | `chezmoi/`, `pdev/` | `~/.config/picom/picom.conf` and `~/.xinputrc` (i3), `~/.local/bin/pde-x-watch` (full only), `~/.config/autostart/pde-x-watch.desktop` (full with i3) | picom composites on the GPU, the i3 session starts no ibus, and a desktop notice names an X client that leaks windows or a busy Xorg; see [the how-to](pdev/docs/how-to/answer-an-x-watch-warning.md) |
| prs | `prs/` | `~/.local/bin/prs` (full only) | Reads your open pull requests on a phone; see [GitHub Pull Request Reviews](chezmoi/README.md#github-pull-request-reviews) |
| Automatic updates | `chezmoi/` | `~/.config/systemd/user/pde-update.{service,timer}` (full only) | Runs `pde-installer update` every hour; set `update_interval` in `~/.config/pde/config.json` to change it. See the [update reference](pde-installer/docs/reference/commands.md#pde-installer-update) |
| pde-check | `chezmoi/` | `~/.local/bin/pde-check` (client and full) | Runs test and lint commands, saves each command's output to a log, and prints a summary of at most 10 lines. Run `pde-check` with no arguments to see how to use it |
| pde-check-branch | `pdev/` | `~/.local/bin/pde-check-branch`, a link to `~/.local/bin/dev-helpers` (full only) | Refuses a badly named new branch before `wt switch` creates it; see `pde-check-branch --help`. Installs without Go builds skip the check |
| pde-quota | `chezmoi/` | `~/.local/bin/pde-quota` (client and full) | Shows how much of each plan limit is used, such as `Claude weekly 48% used`, from numbers it saves in `~/.local/state/pde/quota/`; the OpenCode usage sidebar reads the same numbers. Run `pde-quota show` |
| pde-context | `chezmoi/` | `~/.local/bin/pde-context` (full only) | Prints how much context an agent session uses and its share of the model's window, such as `250k of 1M (25%)`, and adds a note to hand off above 150k. Run `pde-context` in an agent session, or `pde-context --session ID` for another |

Shared configuration lives in `chezmoi/`, including local-file mappings for the complete `ai/` source tree and checksummed remote externals.


PDE owns the installed Claude Code package and the OpenCode Claude adapter
configuration. Installation does not authenticate Claude Code; authenticate it
with `claude auth login --claudeai`. The supported pairing is:

- OpenCode: `@opencode/cli@2.0.26`,
- Claude adapter: `@openchamber/opencode-claude@1.7.0`,

The managed-plugin merge removes stale entries for managed Claude and memory
plugins, preserves unrelated plugins and settings, and appends the pinned
adapter. A full install also sets `autoMemoryEnabled` to false in
`~/.claude/settings.json`, so Claude Code saves no memories. It also drops a
repeated Claude Code hook there.

## Using OpenCode Commands

In OpenCode, type `/command_name` to invoke. These are the same commands
installed from `ai/opencode/commands/`. Each command is a thin wrapper that
loads the matching shared workflow skill from `ai/skills/`, so the workflow
instructions live once in the skill.

| Command | Purpose |
|---------|---------|
| `/design_doc` | Create a technical design document for a feature or system |
| `/create_plan` | Produce a repository-grounded implementation proposal |
| `/review_plan` | Review a plan, PR, commit, or diff for architecture, bugs, and completeness |
| `/implement_plan` | Execute plan phases with verification |
| `/cleanup_plan` | Clean completed plan, worktree, branch, PR evidence, and main state |
| `/research_codebase` | Document how the codebase works (read-only) |

## Using the Shared Workflow Skills

The shared workflow skills are prompt-triggered, not slash commands. Use them
by asking naturally or naming the skill explicitly, in any harness that
loads `~/.agents/skills/`.

| Skill | What it does | Example prompt |
|-------|-------------|----------------|
| `create-plan` | Create a repository-grounded implementation proposal | "Use create-plan to plan the auth refactor" |
| `design-doc` | Draft a technical design document | "Use design-doc to design the new caching layer" |
| `implement-plan` | Execute an approved plan with verification | "Use implement-plan on docs/PDEV-006.md" |
| `cleanup-plan` | Clean completed plan, worktree, branch, PR evidence, and main state | "Use cleanup-plan for the merged auth refactor branch" |
| `research-codebase` | Explain how existing code works | "Use research-codebase to explain how pde-installer install works" |
| `delegate` | Have an agent do a task, review and iterate until it is ready | "Have an agent fix the flaky test, review it until it's ready for me" |
| `herdr-handoff` | Hand work to a new session in a new Herdr workspace, with a handoff file it reads first | "Hand the docs work to a new session" |
| `herdr-hub` | Coordinate other Herdr sessions: pass messages, answer their questions, run merges | "You are the hub of this run" |
| `auto-run` | Brief the user on todo cards and roadmaps, then have a separate hub plan, build, review and file the approved list as PRs | "Set up an auto run", "Build the rest of the roadmap overnight" |
| `session-review` | Review a session for token use and list-price cost, skill fixes to write and jobs a local model could run, then wait for your pick | "Review this session for token usage, skill lessons and local model handoff" |
| `tech-debt` | Find the tech debt that cost past work the most, rank it, open one small pull request per cut and ask you about the rest | "Find the tech debt worth cutting in this repository" |
| `conclude-session` | Close out a session: review it, wait for your pick, then commit skill fixes, open one skill PR and hand off or report | "conclude-session" |
| `daily-shutdown` | Draft the end-of-day shutdown from the day's notes, wait for your approval, then add each block to the daily note; on a midday request, draft only and show the day's cost | "Do the shutdown" |
| `card-writing` | Write or review a kanban card, with your approval before `card new` makes it | "Draft a card: the nightly backup skips my notes folder" |
| `model-routing` | Pick each agent's model from its job kind with `pde_route.py`, and retry a failed job on the next model | "Which model should run these test jobs?" |
| `review-plan` | Review a plan, PR, commit, or diff for architecture, bugs, completeness | "Use review-plan on docs/design-auth.md with focus on security" |

The skills are installed to `~/.agents/skills/`, and the installer copies the
shared `AGENTS.md` into `~/.codex/` and `~/.claude/` so the workflow defaults
stay aligned with the rest of the tree. `install client` installs only
`obsidian-zettel`, `obsidian-daily-note`, `daily-shutdown`,
`plain-direct-english`, `behavior-focused-testing`, `delegate`,
`model-routing`, `skill-fix` and `status-updates`; every other skill
is full-only.

## Privacy Checks

This repository is public. `ci/scan` runs gitleaks with the
rules in `.gitleaks.toml`, which find secrets, personal email addresses, LAN
and tailnet addresses, real home folders, and network-drive paths. It also
blocks the owner's private names, which stay encrypted outside the
repository and are never committed or printed. It also matches topic
regexes kept in the same sops file under `private_patterns`, which catch
phrases that hint at a private topic without naming it. An older sops file
needs that key added before local scans check topics.

- The `privacy` CI check scans the files, each pull request's commits and
  authors, and its title and description. Make it required on `main`. It
  fails when the `PRIVATE_TERMS` or `PRIVATE_PATTERNS` secret is missing.
- `pde-gh-write` runs `ci/scan text` on the title and description of each
  pull request it creates or edits, and refuses the request on a finding.
- Run `uvx pre-commit install` once in each clone to scan every commit; the hook
  needs gitleaks from the aqua profile, and checks private names only where the
  sops list exists. If `core.hooksPath` is set to `.git/hooks`, which pre-commit
  refuses, first run `git config --unset core.hooksPath`.
- Edit the private names, topic regexes and allowed words with
  `ci/terms edit`, then copy them to CI's `PRIVATE_TERMS`,
  `PRIVATE_PATTERNS` and `PRIVATE_ALLOWED` secrets with `ci/terms push`.
  An allowed word is a whole word the scan lets pass even though it holds
  a private name.
- An agent changes one block or allow list term with `request terms add`
  or `request terms remove`. The full profile links `ci/terms` as
  `~/.local/bin/terms`, its approval adapter. A yes in the Herdr popup or
  on the phone changes the list and pushes the secrets.

## Requirements

- An existing Git checkout and Go are required to build `pde-installer`.
- Ubuntu 22.04 or newer on Linux amd64 is required.
- Use an unprivileged user with `sudo` access for missing apt packages and
  the login shell change.
- `vibe run` additionally expects Docker plus provider auth via env vars or `~/.pi/agent/auth.json`.

## Installer Tests

Fast Go tests use temporary homes, local HTTP servers, and small executable
fixtures. They run the production APIs without downloading or compiling full
toolchains:

```bash
go test -C pde-installer ./...
go test -race -C pde-installer ./...
go vet -C pde-installer ./...
```

These tests protect the operations most likely to damage an existing setup:
path containment, package-state decisions, exact version checks, installer
locking, durable recovery, backend activation, and rollback after a later
failure.

Docker is still used to confirm that the command behaves as an unprivileged
process on supported Ubuntu releases:

```bash
./pde-installer/test/run-tests.sh smoke
```

The smoke runs `install`, `doctor`, and `list` as an unprivileged user on Ubuntu 22.04 and
24.04 and confirms that root execution is rejected. Go tests cover managed
configuration transactions and rollback. Install is a dry run in the full
smoke; the terminal suite performs a real installation.
