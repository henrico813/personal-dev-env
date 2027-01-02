# personal-dev-env

This repository is public. Keep names, paths, hosts and addresses from
your machines and work out of every file, commit and pull request.

- Before each push, run `ci/scan commits <remote>/main HEAD`.
- Before each `pde-gh-write pr create` or `pr edit`, run
  `ci/scan text FILE` on the title and description file.
- On a finding, replace the text and scan again. Never search for or
  print the private names the scan found.
- Name a commit's scope, the part in parentheses after its type, for
  the app whose config it changes, such as
  `fix(i3): ...` for a change under `chezmoi/dot_config/i3/`. Use the
  `chezmoi` scope only for chezmoi itself or its templates.
- Before you read or change `hub/`, read `hub/AGENTS.md`.

## Skill routing

- When locating code, tests or docs in the `hub/` crate, load and
  follow the `hub-map` skill.
- When planning, making or reviewing a change to what existing code
  in the `hub/` crate does, load and follow the `hub-change` skill.
- When planning, making or reviewing a change that adds, moves or
  renames a file, folder, command or capability in the `hub/` crate,
  or that fixes a `tests/layers.rs` failure there, load and follow
  the `hub-organize` skill.

## Repository skills

`.agents/skills/` holds the skills that help only in this
repository, such as `hub-map`. The installer does not copy them.
OpenCode, Codex and Pi read them from the checkout, and Claude Code
reads them through the `.claude/skills` link. Pi reads them only
once you trust this project: on its first start here, Pi asks
whether to load the project's own files, and you answer yes. Claude
Code reads this file through `CLAUDE.md`.

`ai/skills/skill-development/scripts/skill_check.py` checks these
skills as it checks `ai/skills/`, and checks the routing lines in
this file with them. `ai/skills/session-review/scripts/trials.py`
runs their `evals/` cases.

A new skill there needs a routing line above, a row in the
installed-layout table in `README.md` that says it is not installed,
its name in `ai/README.md`, and a row in `ai/evals/skill-routing.md`.
It needs no installer entry. It may name any skill in `ai/skills/`,
but no skill in `ai/skills/` and no line in `ai/AGENTS.md` may name
it, as the `skill-development` skill says. Fix its text as
`skill-development` says, since `skill-fix` cannot.

A skill that moves here from `ai/skills/` leaves its installed copy
behind. Add `.agents/skills/<name>` to the part of
`chezmoi/.chezmoiremove` that every profile reads. Add it to
`everyProfile` too, the list for that part in
`pde-installer/internal/chezmoi/template_render_test.go`.

## New skills

The installer copies every file Git tracks in `ai/skills/` to a full
install. A new skill there also needs these entries:

- A row in the installed-layout table in `README.md`, and its name in
  the skill list in `ai/README.md`.
- A row in `ai/evals/skill-routing.md`.
- When a client laptop needs it, an entry in
  `chezmoi/.chezmoiexternal.toml.tmpl`.
- Otherwise, a line in `chezmoi/.chezmoiremove` and in the remove list
  of `pde-installer/internal/chezmoi/template_render_test.go`, so a
  laptop switched to a client install deletes it.

A new `<language>-development` skill has the same kinds of files as
`go-development` and `rust-development`: references, examples and
`references/evaluation.md`. Like them, it sums up or quotes its sources
instead of only linking them.

## Deploy a branch

- To deploy a branch on a PC, run
  `pde-installer install --repo-root <branch worktree>`. To restore,
  run `pde-installer install --repo-root <main checkout>`. Until you
  restore, the hourly `pde-installer update` skips that PC, since it
  updates only an install from main.

## Agent tools

- Build an agent tool as a command-line program, or an MCP server,
  that any agent harness can run. Never build it as a plugin for one
  harness. Turn the tool on only for the skills that use it, not
  for every skill.
- Design approval and notification screens for the phone first.
  Fit Herdr's popup, 40 columns by 16 lines, and the cards of the
  Moshi phone app, about 37 columns wide. Put the lines that identify
  the request first.
- When a tool is retired, delete it and name only the tool that
  replaced it. Never warn readers about the old one.
- Run scratch `opencode` commands as `opencode run --standalone`, with
  `XDG_CONFIG_HOME` set to a scratch folder. A command without
  `--standalone`, such as `opencode models`, reaches the user's
  running OpenCode service. Leave `XDG_DATA_HOME` alone, since it
  holds the credentials.
