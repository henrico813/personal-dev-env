# Run the comment checker

Run the review tool's comment check in the repository:

```bash
glimmer check-comments --base <commit your task started from>
```

If your harness lists glimmer's MCP tools, even under a prefix, use
`check_comments` in place of the command. `glimmer help mcp` says
what it takes.

Read `glimmer help check-comments` before the first run. It says what
each part of the JSON reply means, and to list each reported finding
in your final message. Edit a reported finding's text only where
Editing and review in SKILL.md allows a later pass to change existing
prose. For a finding noted `approved`, follow the `comment-review`
skill instead.

Act on each failure by its rule:

- `approved`: you changed a comment the owner approved. Put back the
  owner's text, or ask to change it as the `comment-review` skill
  says.
- `approved-removed`: you removed a comment the owner approved, and
  its code stays. Put the comment back.
- `filler` or `avoided-word`: fix the sentence. The finding's
  `detail` gives the phrase to cut or the word to use instead.
- `verb-first`, failed or reported: act as
  [function-names.md](function-names.md) "A reported word" says.
- `one-word-name`: rename the function so its call says what it does
  or returns, such as `run_checks` for `run`.
- `one-word-name`, reported: the name is a method's. Its receiver may
  say what the one word leaves out, and an interface or base class the
  check cannot see may require it. Read the call with its receiver, as
  "Function names" in SKILL.md says. Keep the name when that call says
  what it does or a type requires the name, and list it in your final
  message. Otherwise rename it.
- `long-condition`: name each part the `detail` lists before the
  condition, as "Code that explains itself" in SKILL.md says. The
  check does not fail a call whose function and arguments are plain
  names or fields, such as `is_ready(job)` or `rows.is_empty()`,
  since it cannot tell the small function that rule allows from any
  other call. Name such a call too when it is not that small
  function.
- `inner-comment`: move what the comment says that the code cannot
  show into the doc comment or docstring above it, then cut the
  comment. When the doc comment says it already, only cut the comment.
  The check reads only the first line inside. Apply the rule to the
  other comments inside the same function or type too.
- Any other rule: rename the function or fix the comment.

Run the check again until `result.failures` is empty. A function you
renamed keeps its comment without a failure, and the owner is asked
about that comment as a new one, so you list no renames.
