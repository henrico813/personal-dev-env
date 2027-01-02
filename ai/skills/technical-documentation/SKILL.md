---
name: technical-documentation
description: >-
  Writes and reviews the docs a repository keeps for its readers:
  READMEs, guides, runbooks, reference pages, other pages in a docs
  folder, and records of design choices kept in the repository, such
  as an `adr/` folder. It follows the doc layout the repository
  already has, generates reference pages from the code where it can,
  and hand-writes the steps and the reasons. Use when planning,
  writing, changing or reviewing such a page, or when a README has
  grown too long for one page. Not for comments, docstrings and names
  inside code, which the `self-documenting-code` skill owns, for agent
  skills and `AGENTS.md` rules, which `skill-development` owns, or for
  the wording of one sentence, which `plain-direct-english` owns.
  Design docs written to the Obsidian vault belong to `design-doc`,
  research documents written to the vault to `research-codebase`, and
  implementation plans to `create-plan`. An explanation page that the
  repository keeps, even one on how existing code works, belongs to
  this skill.
metadata:
  scope: personal
---

# Technical Documentation

Repository documentation is the set of pages a repository keeps for
its readers: READMEs, tutorials, how-to guides, runbooks, explanation
pages, reference pages and records of design choices. A reader looks
for a page where the repository's other pages are, and trusts a
reference page to match the code. This skill says where a page goes,
which pages a program generates and which a person writes, and how to
keep them true.

A record of a design choice kept in the repository, such as a page
in an `adr/` folder, is a repository doc and follows this skill. Only
a design doc written to the Obsidian vault follows the
[design-doc](../design-doc/SKILL.md) skill. Comments, docstrings and
names inside code follow the
[self-documenting-code](../self-documenting-code/SKILL.md) skill.
Write each sentence of a page as the
[plain-direct-english](../plain-direct-english/SKILL.md) skill says.

## Inputs

- The page to write, change or review, and the reader it is for.
- A checkout of the repository, with its README, its docs folders
  and any rules for docs in its `AGENTS.md`, `CONTRIBUTING.md` or
  style guide.
- For a review, the changed pages and the code they describe.

## Follow the layout the repository has

The repository's own layout wins over every default in this skill,
since its readers already look for pages there. Before you write a
page:

1. Read the rules for docs in the repository's `AGENTS.md`,
   `CONTRIBUTING.md` or style guide. They win over this skill.
2. List the docs the repository tracks. Use a shell when you may
   run one, and the file search tool when you may not:

   ```bash
   git ls-files '*.md' '*.rst' '*.adoc' | head -n 50
   ```

3. Put the new page beside the pages of its kind, and copy their file
   names, headings and tone. A record of a design choice goes in the
   folder that holds the repository's other records, such as `adr/`,
   not in a new folder.
4. Link the new page from the page or index that lists its siblings.

Start a new layout only when the repository has none for the page, as
"Split a README that grew too long" says. Never move or rename
existing pages to fit a default, unless the user asks: links and
readers depend on them.

## Generate reference, write the rest

A reference page holds exact facts a reader looks up, such as
commands, flags, settings and file paths. When the repository has a
generator for it, such as a `--help` dump, a schema or an API doc
tool, run the generator instead of editing its output. A hand-typed
copy goes stale the next time the code changes. When there is no
generator, write the page from the code, and check each fact against
it.

Write these pages by hand, since no program knows what they say:

- A tutorial: the fewest steps from a fresh checkout to one working
  result.
- A how-to guide: the steps of one task, each with a short reason
  when the reason is not obvious.
- An explanation page: why the parts exist and how they work
  together, with the choices the code cannot show.

Do not build a tutorial, how-to guide or explanation page from a
command's `--help` text alone. A reader also needs the task the
command serves and the reason for each step.

## Write a page

- Give each page one kind and one reader task. A page that mixes a
  tutorial with reference tables serves neither reader.
- Use plain headings that name the task or the thing, such as
  "Restore a backup", not "Overview of restore capabilities".
- Put the command or the answer first, then the detail.
- Put each command in a code block the reader can paste whole.
- Check each claim against the code, a test or a run.
- Change a page in the same change as the code it describes, so no
  page describes code that is gone.

## Split a README that grew too long

Use this default only when the repository has no layout of its own
for the pages, as "Follow the layout the repository has" says.

A component whose README has grown too long for one page, such as a
tool with several commands, gets its own `docs/` folder. Split it into
the four page types of the Diataxis docs framework: tutorials, how-to
guides, explanation and reference. Ask the user which types they want
before you write any.

The folder's README only points the reader to the right page. It says
which page to read for each task, with one sentence on what each page
type is for, as "Generate reference, write the rest" describes them.

## Review a page

In a review, edit nothing. Report each finding with its file and
line, the reader it misleads, and the smallest fix. Look for:

- a page outside the layout the repository has
- a reference fact that differs from the code, or a generated page
  edited by hand
- a step that fails on a fresh checkout, or that gives no reason
  where one is needed
- a page that mixes two kinds, such as a tutorial and a reference

Say `No findings.` when the pages are accurate and in their place.

## When a tool is missing

- When a reference generator fails, say so and leave its output
  unchanged. A hand edit is lost on the next run.

## Final checks

- Each new page sits with the pages of its kind and is linked from
  their index.
- No default layout replaced one the repository had.
- You asked the user before you made a new docs folder.
- Each reference page came from its generator, or you checked each
  of its facts against the code.
- Each page changed with the code it describes.

## References

- [references/evaluation.md](references/evaluation.md): the cases
  that test this skill. Read it only to test or change the skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above.
When the user corrects how you write, place or review a repository's
docs, follow [skill-fix](../skill-fix/SKILL.md) with the skill name
`technical-documentation`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
