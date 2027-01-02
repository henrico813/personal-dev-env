# How the writing and doc skills split the work

Four skills split the writing in this repository: code, repository
docs, sentences, and which files a skill or page change here touches.
Each rule has one place to change. Two more skills own other text:
`skill-development` owns the text of skills and `AGENTS.md` rules,
and `git-messages` owns commit and pull request text.

| Text | Skill | Where it lives |
| --- | --- | --- |
| Names, code shape, comments and docstrings inside code and tests | `self-documenting-code` | `ai/skills/`, installed by `pde-installer` |
| Pages a repository keeps, such as READMEs, guides and reference pages | `technical-documentation` | `ai/skills/`, installed by `pde-installer` |
| Each sentence, in code comments, docs and pull request text alike | `plain-direct-english` | `ai/skills/`, installed by `pde-installer` |
| Which files a skill change here touches, and where a page here goes | `pde-repo` | `.agents/skills/`, read from the checkout |

An agent loads `plain-direct-english` beside the other skills, since
every comment, page and pull request is made of sentences. The first
three work in any repository. `technical-documentation` follows the
doc layout a repository already has, so it gives no layout of its own
for this one. `pde-repo` holds the facts that only hold here, such
as the installer files a new skill needs, like
`chezmoi/.chezmoiremove`, and the `docs/` layout that `ai/docs/`
copies from `hub/docs/`. How to write that skill's text stays with
`skill-development`. The installer never copies `pde-repo`, so other
repositories never load it by mistake.

## Why the skills page is generated

`README.md` and `ai/README.md` listed every skill by hand, so each new
skill needed two more hand edits that nothing checked. Now
`.agents/skills/pde-repo/scripts/build_skills_reference.py` writes [the
skills page](../reference/skills.md) from each `SKILL.md` and the two
`AGENTS.md` files. Each row holds the skill's name, the first sentence
of its description, and which `AGENTS.md` names it in backticks. Only
the global table has a Workflow column, which says whether the skill
runs a whole workflow. The global table checks `ai/AGENTS.md`, and
the repo-local table checks the top `AGENTS.md`. A skill that file
does not name shows `description only`, so a session loads it from
its description or from another skill that points to it.

`ai/tests/test_skills_reference.py` runs the script with `--check` in
CI. A change that alters a row fails that test until the page is
written again. A row changes when a skill is added, removed or
renamed, when the first sentence of its description or its workflow
flag changes, or when an `AGENTS.md` starts or stops naming it.
