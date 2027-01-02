---
name: pde-repo
description: Organizes the skills and docs of personal-dev-env. It
  lists the files that a new, moved, renamed or removed skill in
  ai/skills/ or .agents/skills/ must also change, says where a page in
  ai/docs/ goes, and regenerates ai/docs/reference/skills.md, the list
  of every skill. Use when adding, moving, renaming or removing a
  skill in this repository, when changing a skill's frontmatter or a
  routing line, or when writing or changing a page in ai/docs/. Not
  for the text of a skill, which skill-development owns, or for the
  words of a doc page, which technical-documentation owns.
metadata:
  scope: personal
---

# PDE Repo

This repository keeps two kinds of skills. A global skill lives in
`ai/skills/`, and `pde-installer` copies it to a full install. A
repo-local skill lives in `.agents/skills/` and helps only in this
checkout. Other skills call these two kinds a "shared skill" and "a
repository's own skill". Each kind needs other files changed when a
skill is added, moved, renamed or removed, and a generated page,
`ai/docs/reference/skills.md`, lists them all. This skill names those
files. Write the skill's own text as the `skill-development` skill
says, and each doc page as the `technical-documentation` skill says.

## Inputs

- A checkout of personal-dev-env, with a shell at its top folder.
- The skill to add, move, rename or remove, or the doc page to write.

## Add a global skill

The installer copies every file Git tracks in `ai/skills/` to a full
install. A new skill there also needs:

- its routing line in `ai/AGENTS.md`, as `skill-development` says;
- a row in `ai/evals/skill-routing.md`;
- when it runs a whole workflow, a row with an example prompt in the
  `## Using the Shared Workflow Skills` table of `README.md`;
- when a client install needs it, its name in three places: the
  `eq $skill ...` allow list in `chezmoi/.chezmoiexternal.toml.tmpl`,
  not a new block; the `want` list of `TestClientGetsOnlyAllowedSkills`
  in `pde-installer/internal/chezmoi/template_render_test.go`; and the
  `install client` sentences of `README.md` and `ai/README.md`;
- otherwise `.agents/skills/<name>` in the full-only block of
  `chezmoi/.chezmoiremove`, whose `#` line says only full installs
  these, and in the `fullOnlyFiles` list of that test file, so a
  laptop switched to a client install deletes it;
- a fresh skills page, as "Regenerate the skills page" says.

A new `<language>-development` skill has the same kinds of files as
`go-development` and `rust-development`: references, examples and
`references/evaluation.md`. Like them, it sums up or quotes its
sources instead of only linking them.

## Add a repo-local skill

The installer does not copy `.agents/skills/`. OpenCode, Codex and
Pi read those skills from the checkout, and Claude Code reads them
through the `.claude/skills` link. Pi reads them only once you trust
the project: on its first start here, it asks whether to load the
project's own files, and you answer yes. Claude Code reads the top
`AGENTS.md` through `CLAUDE.md`.

A new skill there needs:

- its routing line under Skill routing in the top `AGENTS.md`;
- a row in `ai/evals/skill-routing.md`, and its name in that file's
  list of skills whose rows run at the checkout's top folder;
- a fresh skills page, as "Regenerate the skills page" says.

It needs no installer entry. It may name any global skill. Write and
fix its text as `skill-development` says in "Where a rule goes" and
"A repository's own skill".

`ai/skills/skill-development/scripts/skill_check.py` checks these
skills and the top `AGENTS.md` as it checks `ai/skills/`.
`ai/skills/session-review/scripts/trials.py` runs their `evals/`
cases.

## Move, rename or remove a skill

A global skill that is renamed, removed or moved to `.agents/skills/`
leaves its installed copy behind, where it still loads. Add
`.agents/skills/<old name>` to the part of `chezmoi/.chezmoiremove`
that every profile reads, under a `#` line that names what replaced
it, or that says it was removed when nothing did. Add it to
`everyProfile` too, the list for that part in
`pde-installer/internal/chezmoi/template_render_test.go`.

Then change the old name to the new one after a rename, or drop it
after a move or removal, in each place below that holds it:

- for a full-only skill, one that client installs leave out, its line
  in the full-only block of `chezmoi/.chezmoiremove` and in
  `fullOnlyFiles`;
- for a client skill, the `eq $skill ...` allow list, the `want` list
  of `TestClientGetsOnlyAllowedSkills`, and the `install client`
  sentences of `README.md` and `ai/README.md`;
- for a workflow skill, its row in the
  `## Using the Shared Workflow Skills` table of `README.md`;
- for a repo-local skill, the list of repo-local skills in
  `ai/evals/skill-routing.md`;
- each routing line and each `ai/evals/skill-routing.md` row that
  names the old skill.

A move to `.agents/skills/` also does what "Add a repo-local skill"
says, so its routing line moves from `ai/AGENTS.md` to the top
`AGENTS.md`. Then regenerate the skills page.

## Regenerate the skills page

`ai/docs/reference/skills.md` has one row per skill, made from the
frontmatter of each `SKILL.md` and the two `AGENTS.md` files. Never
edit it by hand. After any change to a skill's folder, its
frontmatter or a routing line, run:

```bash
python3 .agents/skills/pde-repo/scripts/build_skills_reference.py
```

- Exit 0: it wrote the page. Read `git diff` of the page, and commit
  it with the skill change.
- Exit 2: a `SKILL.md` has no frontmatter, `name` or `description`,
  or its `name` differs from its folder, or `ai/skills/`,
  `ai/AGENTS.md` or the top `AGENTS.md` is missing. Fix what it names,
  then run it again.

`ai/tests/test_skills_reference.py` runs the script with `--check`,
which writes nothing. It exits 1 and prints a diff when the page is
stale, so CI fails until you run the script again.

`skill-fix` keeps one fix pull request for each PC, and each fix in
it is one commit that changes one skill's folder. A fix that changes
the first sentence of a description leaves the page stale, so CI
fails on that pull request. Never commit the page on the fix branch,
since its commits stay inside skill folders. Tell the user, and
regenerate the page in a normal pull request.

## Place a page in ai/docs

- `ai/docs/` holds the pages about the skills and the `ai/` tree. It
  keeps the layout of `hub/docs/`: a README that only points to
  pages, and a `tutorials/`, `how-to/`, `explanation/` or
  `reference/` folder once it has a page.
- Link each new page from `ai/docs/README.md`;
  `ai/tests/test_skills_reference.py` fails on a page it does not
  link.
- Write each page, and run the script of each generated page, as the
  `technical-documentation` skill says.

## Guardrails

- Never install a repo-local skill to `~/.agents/skills/`, since
  it would then load in every repository.

## When a tool is missing

- If `build_skills_reference.py` cannot run, say so, and leave the
  page unchanged, as `technical-documentation` says.

## Final checks

- Each file this skill lists for the change is changed.
- The script's `--check` prints that the page is up to date.
- Each new page in `ai/docs/` is linked from its README.

## References

- [Evaluation cases](references/evaluation.md): the three cases that
  test this skill. Read them only when you change the skill.

## Remembering corrections

When the user corrects how you organize skills or docs here, offer
once to fix this skill's text in a normal pull request, as the
`skill-development` skill says.
