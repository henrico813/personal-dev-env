---
name: tool-names
description: Names command-line tools so that a new user can tell
  each tool's job from its name. Covers each command, subcommand,
  script, program and package that a change adds or renames. A name
  uses whole words taken from the tool's job and leaves out the
  project's own name, and the name of a command, subcommand, script
  or program has no dash inside it. Use before naming or renaming a
  command, subcommand, script, program or package, or a shell function
  that a person types as a command, and when reviewing such a name.
  Not for function or method names, which the self-documenting-code
  skill owns, or for test names, which the behavior-focused-testing
  skill owns.
metadata:
  scope: personal
---

# Tool Names

A new user meets a tool by its name first, often in a list of other
tools, and has not read the project's docs. These rules cover each
command, subcommand, script, program and package that a change adds
or renames. They also cover a shell function that a person types as
a command.

A package here is one that a user installs, such as one on PyPI or
npm. A code package inside a program, such as a Go package, follows
its language's skill.

## Inputs

- The tool's job, from the task or the code.
- The names of the tools and subcommands beside the new one, such as
  the list that the parent command's `--help` prints.

## Take the name from the job

Follow these steps in order, so each name has one answer:

1. Say the tool's job in one plain English sentence, such as "it
   checks that each quote is in its file".
2. Use one whole word that says the job, when one word does, such as
   `announce` or `archive`. The word need not appear in the
   sentence, but a new user must know it.
3. Otherwise put the thing the tool works on first and the verb
   second, as a parent and its subcommand: `quotes check`, never
   `check-quotes`. For a new program with no parent, that makes a
   new parent program, `quotes`, whose first subcommand is `check`.
4. Name a new subcommand under a parent that exists by steps 2 and 3
   below that parent. Use one word when it says the job, such as
   `photos crop`. Otherwise use a nested subcommand, such as
   `notes sync check`. Use a flag when the second word only changes
   how the command runs, such as `photos delete --blurry`.

These rules hold at every step:

- Use whole words a new user would say aloud. Avoid short forms only
  the team knows, such as `kb` for kanban board.
- Never run two words together, as `checkquotes` does. A new user
  says two words aloud there, so the name breaks the rule above.
- Leave out the project's own name or prefix: name the Acme
  project's release tool `release`, not `acme-release`. The
  project's name tells a new user nothing about the job, and it ties
  a tool to one project when the tool could serve others.

## No dash inside a name

- Put no dash inside the name of a command, subcommand, script or
  program, or of a shell function that a person types as a command:
  never `check-quotes`, and never `notes sync-check`. The user then
  types each word on its own, so related commands share one parent,
  and that parent's `--help` lists them together.
- A name that needs two words takes the form that steps 3 and 4
  above give it.
- A name that already has a dash keeps it until the user asks to
  rename it, since scripts and people already call it by that name.
  A new name beside it still has none.
- A prefix the platform requires, such as `git-` for a Git
  subcommand, keeps its one dash, since Git finds the subcommand by
  that prefix. The name holds no other dash: the program
  `git-quotes` runs as `git quotes`.
- A package name may hold a dash, since many package registries join
  a name's words with one. The command that the package installs
  still has none.

## Final checks

- The name says the tool's job in whole words, without the project's
  own name or prefix.
- No command, subcommand, script or program name that the change
  adds or renames holds a dash, other than the one dash of a prefix
  the platform requires.
- No name runs two words together.
- Each name that had a dash before the change still has it, unless
  the user asked to rename it.

## References

- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

When the user corrects how you name a tool or review a tool's name,
follow [skill-fix](../skill-fix/SKILL.md) with the skill name
`tool-names`, and offer once to fix the skill's text.
