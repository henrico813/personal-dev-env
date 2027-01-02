---
name: self-documenting-code
description: Use when planning changes to, writing, changing, or reviewing source code or automated tests where comments, docstrings, inline explanations, or function names affect maintainability, onboarding, or correct use.
metadata:
  scope: personal
---

# Self-Documenting Code

Write source documentation that helps a developer unfamiliar with the repository
understand, use, test, and safely change the code.

Assume the reader knows the programming language but does not know this
repository, its design history, project-specific terms, or failure modes. Write
for that reader without labeling them as a beginner or junior in source text.

This skill sets the cross-language baseline. Follow stricter language,
framework, safety, and repository requirements when they apply.

## Code that explains itself

Make the code answer a reader's questions first, through its names
and its shape. A comment holds only what the code cannot say, such as
why it exists or what can go wrong. When code can be read two ways,
change its shape rather than add a comment.

For example, a function takes `a`, or both `b` and `c`:

```python
if a:
    return use_a(a)
if not b or not c:
    raise ValueError("pass a, or b and c")
return use_bc(b, c)
```

The guard is correct, but its `or` reads like the "or" in the error
message, so a reader may think either `b` or `c` is enough. This
version is clearer, since each choice gets its own return:

```python
if a:
    return use_a(a)
if b and c:
    return use_bc(b, c)
raise ValueError("pass a, or b and c")
```

Name each part of a long condition, in tests too. A long condition is an
`if`, `while` or ternary condition that joins two or more parts with
`&&`, `||`, `and` or `or`. Before the condition, name each call,
comparison or computation in it, as a local value or a small function,
even `err != nil`, `firstErr == nil` or `len(got) != 1`. Each part left
is then a plain name, a field or the negation of one, so the condition
reads as a sentence. A local value runs once, before the condition, so
make a part a small function when it must not run early, as `p.x > 3`
waits for `p != nil`, or must run on each pass of a `while`:

```go
failed := err != nil
isFirstFailure := firstErr == nil
if failed && isFirstFailure {
```

When a comment spends most of its words on how the code works, rather
than why it exists or what can go wrong, simplify the code instead.
Split it, name its steps, or move setup into named helpers. Long tests
need this most often. In review-only work, report each place that
needs a clearer shape instead of changing the code.

## Edit gate

Unless documentation is required by an applicable language or repository rule,
edit only when a specific, supported fact needed for safe use or maintenance is
missing, false, or unreasonably hard to discover. Otherwise make no source
change, even when asked to "improve" documentation. Prose derived directly from
a name, signature, single statement, or a test's name, inputs, and assertions is
a restatement and must not be added. Accurate existing documentation need not be
exhaustive: do not revise it merely to add another true detail, section, or
phrasing. Once accurate documentation covers the needed fact, repeating the
same request against unchanged code must produce no further edit.

Look more closely when code has:

- public behavior that is not clear from the signature
- important side effects, errors, retries, rollback, or partial failure
- state transitions, ownership, lifetime, concurrency, or ordering rules
- surprising branches, defensive checks, compatibility behavior, or workarounds
- non-obvious units, limits, defaults, or values whose origin matters
- behavior that requires following several callers or helpers to understand
- tests whose importance is not clear from the name, inputs, and assertions

Function length is only a signal to inspect more carefully. Do not use line
thresholds, comment quotas, or mandatory docstrings for private helpers.
Test helpers and fixtures are the exception; see Tests.

A short function with dangerous side effects may need more explanation than a
long but straightforward function.

## Scale to complexity

Use the smallest explanation that lets the reader work safely.

- **Simple and obvious:** usually add nothing.
- **Moderate:** use a short docstring or comment for behavior, side effects,
  failures, or assumptions that are not obvious.
- **Complex or high-risk:** use a useful function, class, or module docstring
  plus targeted comments at the branches, phases, or transitions that need
  local context.

Do not turn a large function into a wall of prose.
Simplify the code first, as "Code that explains itself" says.

## Write plain, direct English

Load and follow the `plain-direct-english` skill whenever you write or
review a comment, docstring or doc.

Prefer short sentences and concrete words. Write for comprehension, not for
sounding formal.

Avoid vague filler such as:

- "This function is responsible for..."
- "This method facilitates..."
- "This provides a robust mechanism for..."
- "This seamlessly handles..."

Describe the actual behavior instead.

Bad:

```python
def save_config(path, data):
    """Provides a robust mechanism for persisting configuration data."""
```

Better when the behavior matters:

```python
def save_config(path, data):
    """Replace the config without leaving a partial file after a failed write."""
```

Technical terms are fine when they are the clearest words. Explain
project-specific terms when a new contributor would not know them. Do not repeat
type information that is already obvious from the signature.

When the project has a dictionary of terms, such as the glossary in
its design doc, use its words with its meanings in the names, error
codes, test names, comments and PR text you write. Do not give a
dictionary word another meaning, and do not coin a new word for an
idea it already names.

Treat code, tests and docs as public. Leave out secrets and anything
that identifies the user, their machines, their work or their private
places.

When writing or reviewing comments, check each one against
[references/comments-readers-reject.md](
references/comments-readers-reject.md),
which lists what readers reject, each with a bad and a better example.

## Keep claims true

Support documentation with the code, tests, requirements, existing docs, or
relevant history.

Do not invent a reason because one sounds plausible. If the reason for a strange
value or design choice is unknown, describe useful observable behavior or report
the uncertainty.

Do not turn a suspected bug into documented intended behavior. If documentation
disagrees with the implementation or tests, surface the disagreement.

## Functions, classes, modules, and comments

For public or exported APIs, follow language and repository conventions. Explain
what a caller needs to use the API correctly: important behavior, parameter
meaning, results, side effects, failures, ordering, ownership, or state rules.

Do not start a doc comment with the name it documents, such as
`// Total returns ...`, in any language; the one exception is a Go
package comment, which starts with `Package <name>`.

Do not restate or add to a doc comment in a comment inside the code it
documents, such as a comment on the first line of a function's body or
above a struct's first field. A reader looks for what a function or
type is for in its doc comment, and one line there is often enough.
Move a fact the code cannot show into the doc comment, within the
length rules of its language. Cut the rest of the inner comment. A note
a tool reads, such as Rust's `// SAFETY:`, stays where the tool looks
for it. So does the comment above each step of a long test, as Tests
says. "A comment under a doc comment" in
[references/comments-readers-reject.md](references/comments-readers-reject.md)
shows a bad and a better example.

When a module you add or change has a main flow through a few public
functions or methods, and a reader cannot tell where it starts, name
them in the module or package doc as the ones to read first. Put them
before their helpers in their file. Keep any ordering rule of the
language's style guide or the repository, such as a Go style that puts
types first.

Private functions do not need docstrings merely because they exist.
Test helpers and fixtures are the exception; see Tests.

Use inline comments for local context such as:

- ordering that must not change
- a branch that protects an important edge case
- a workaround for an external limitation
- a state transition that is easy to misuse
- a value whose unit or source is not obvious

Do not narrate statements.

Bad:

```python
# Increment the retry count.
attempts += 1
```

Useful:

```python
# Do not retry after a partial write; the device may already contain new data.
if wrote_any_bytes:
    return PARTIAL_WRITE
```

In Rust and TypeScript, use no colon in a comment, doc comments
included, except inside code or a URL. Go and Python have the same
rule below. A Rust `// SAFETY:` comment keeps its colon, because
Clippy looks for it. The comment checker does not check colons in
these languages, so check them yourself.

## Function names

These rules cover functions and methods that the change adds or
renames, and their bodies. They do not cover test functions, which
follow `behavior-focused-testing`, or names required by the language,
a framework, or an implemented interface, such as `main`, `String()`,
`__repr__` or `Drop::drop`.

Apply DAMP: Descriptive And Meaningful Phrases to names and function
bodies.

Every function name must contain at most seven words. Count snake_case
and camelCase/PascalCase word boundaries; an acronym counts as one
word. Do not evade the limit through obscure abbreviations or
concatenation.

Name actions with verbs first, such as `parse_config` and
`write_report`. Name boolean queries clearly, such as `is_empty`.
Ordinary getters omit `get_`: `report.title()`. Use `as_` for cheap
views, `to_` for conversions that do work, and `into_` for conversions
that consume the value. Use the language's casing: `ParseConfig` in
Go.

```text
parse_config
write_report
is_empty
to_json
ParseConfig
```

In every language, start each function and method name with a verb,
even one that returns a value: `count_rows`, not `row_count`. Before
you keep a name with no verb, or one the comment check reports, read
[references/function-names.md](references/function-names.md), and in
Rust [references/rust-names.md](references/rust-names.md) too.

Name what the function does or returns, not merely its input or type.
Avoid vague names such as `check` and `save`. Use module or class
context to avoid repetition while keeping call sites understandable.
Put additional detail in the body.

Read each function and method name as its caller writes it, with the
package, module or receiver in front, such as `store.Load(id)`. This
holds for private names too, since a maintainer reads their calls the
same way. When that call does not say what it returns or does, rename
it, such as `store.LoadInvoice(id)`. A verb alone, such as `Process`,
`Handle` or `Run`, is as vague as a bare noun. A receiver and argument
can say the rest, as in `hours.covers(time)`. When you review a
change, report each function and method name that fails this test.

Avoid function names that differ by one letter, like `check_comment`
beside `check_comments`; readers confuse them. The exception is a
plural that only runs the singular on each item.

A command, subcommand, script, program or installable package is a
tool, not a function. Name it as the `tool-names` skill says.

## Tests

Make a test understandable from its name, visible inputs, and assertions first.

Add a test docstring or comment only when a developer still would not know what
behavior the test protects or why breaking it matters.
This covers comments and longer docstrings beyond the short doc below.

Do not describe obvious Arrange, Act, or Assert steps. Do not claim more
protection than the assertions establish. Explain shared suite context once
instead of repeating it above every test.

A test long enough that its steps are not obvious, such as one that
starts threads or fake processes, gets a comment before each step.
Each comment is one short sentence on what the step sets up or checks.

If the test is already clear without prose, no docstring is required.
Here that means its short doc is enough.

Every test gets a short doc, even a clear one. The doc says what
must stay true and what a user or caller loses if it breaks, beyond
what the test's name already says. Keep the language's docstring form,
such as Python's summary line and paragraph.

Give every test helper and fixture, private ones included, at least a
one-line doc that says what it stands for, such as "A config file with
no version line." A language skill may ask for more, such as an
argument section.

## Docs folders

A new component too large for one README, such as a tool with several
commands, gets its own `docs/` folder. Split it into the four page
types of the Diataxis docs framework: tutorials, how-to guides,
explanation and reference. Ask the user which types they want before
you write any.

The folder's README only points the reader to the right page. It says
which page to read for each task, with one sentence on what each page
type is for. An explanation page shows how the parts work together.
A reference page holds exact facts, such as paths and
commands.

## Editing and review

When source code or tests change:

1. Identify the concrete reader question that the code, types, names, and tests
   do not already answer. If there is none, do not add or rewrite prose.
2. Read each changed function, class, module, or test as a complete unit,
   including existing comments and docstrings that were not edited.
3. Check whether existing documentation became false or incomplete.
4. Add only useful missing context and remove new filler or narration.
5. Treat documentation already present in the working tree, including
   uncommitted text, as existing documentation. Preserve it when it is accurate
   and already resolves the identified reader question. A repeated generic
   request is not new evidence that more detail is needed and must not by itself
   cause another edit. On a later pass over unchanged behavior, edit existing
   prose only to fix a specific false or unsupported claim, an omission that
   makes it misleading for safe use, or an applicable convention violation;
   otherwise leave it byte-for-byte unchanged. Do not broaden, reformat, or
   polish it merely because more implementation details could be stated.
6. Keep edits within the task's scope.
7. Verify documentation claims against the implementation and tests when
   practical.

Write and review comments after behavior, tests, and names have
settled, because a later rename or behavior change makes reviewed
comments false. When one task changes all of these, do them in this
order: behavior and tests, then names, then comments, then the owner's
review of the comments, last.

For abstract or injected I/O dependencies, distinguish method calls from their
effects. Do not infer storage, mapping, durability, verification, or rollback
guarantees from method names. A slice bound does not prove the slice contains
that many items, and passing data to a write-like method does not prove how much
was accepted, persisted, left behind, or later restored. State stronger effects
only when the interface and checked behavior establish them; otherwise describe
only the call order or attempted operation. Do not add parameter, result, or
caller remediation sections unless they answer a supported, useful reader
question.

When the useful fact is failure ordering, document that fact without implying a
completed write or prescribing unsupported caller action.

Bad:

```python
"""Writes the first chunk before validation. Callers must repair partial output."""
```

Better:

```python
"""Validation follows the call to ``writer.write``, so failure does not mean no write was attempted."""
```

For documentation-only work, do not change behavior, public signatures, test
names, test inputs, or assertions unless the user explicitly requests it.

A valid outcome is no documentation change.

During implementation, make supported in-scope documentation fixes
automatically. During review-only work, report findings without editing unless
the user explicitly asks for fixes.

When a subagent checks whether terms make sense to a new contributor,
give it only the code and tests, not the design doc or plan. Check
claims against requirements yourself.
To check the words against the project's dictionary, use a second
subagent that also gets the dictionary, so the first stays code-only.

If a documentation issue reveals unclear requirements or a possible code bug,
report it instead of hiding it with prose.

## The owner's comment review

The `comment-review` skill puts code comments in front of the user
who approves them, called the owner here, and holds every rule on
comments the owner approved. Load and follow it to start a review,
and before you change or remove a comment the owner approved, even
when a plan says to.

## Comment checker

For Go, Python or Rust files whose code you write or review, run
the review tool's comment check in the repository, as
[references/comment-checker.md](references/comment-checker.md) says.
Read it before the first run, for how to act on each finding. Fix
each failure and run the check again until none is left.

If `glimmer` is not on `PATH`, say in your final message that the
comment check did not run, and check this skill's rules on comments,
function names and long conditions yourself.

## Go and Python rules

In Go and Python, these rules apply on top of the ones above:

- Keep each `//` or `#` comment to at most two sentences.
- Use no colon in a `//` or `#` comment, except inside code or a URL.

In Go, a `Deprecated:` or `BUG(who):` note may keep its colon and
length. `check-comments` checks these rules in Go and Python files.
In Go, Python and Rust files it checks verbs first, one-word names,
the seven-word limit, doc comments that start with their name, an
inner comment right after a doc comment, and long conditions. It checks
only the names, comments and conditions your task added or changed.

## Python rules

In Python, these rules apply on top of the ones above. Where they
differ, as for docstrings on private helpers and clear tests, these
win:

- Give every function, method and class a docstring, tests and
  fixtures included.
- Start each docstring with a one-line summary that fits on its first
  line.
- Follow a test's summary with a paragraph on why the test matters.
- Never invent a docstring section, such as `Why it matters:`; write a
  plain paragraph instead.

`check-comments` checks these rules too, in code your task added or
changed. Changing any line of an old function makes it ask for that
function's docstring, so add one. Leave other old functions'
docstrings for a separate change. A function moved from a deleted
file into a new one counts as old, with or without `git mv`.

## Completion check

Before declaring source or test work complete, check:

- each check and branch reads one way from its names and shape, and
  no comment explains how code works that a clearer shape could show
- each long condition, in tests too, holds only plain names, fields
  and their negations, with each call and comparison named first
- changed documentation is still accurate
- important behavior does not require unnecessary tracing
- new prose does not merely repeat the code
- stated reasons are supported
- test explanations match what the assertions prove
- every test has a short doc, and every test helper and fixture at
  least a one-line doc
- the amount of documentation fits the code's complexity and risk
- each function and method name you add or review says what it does
  when read as its caller writes it
- no comment inside a function, method or type restates or adds to
  its doc comment, and each fact the code cannot show is in the doc
  comment
- each function name you add starts with a verb, in every language;
  `check-comments` reports no failures, and each reported name is
  renamed or listed in your final message

Fix supported in-scope issues once. Do not start an open-ended prose polishing
loop.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above,
but not over the `comment-review` rules on approved comments. When the
user corrects how you write or review code comments, docstrings or
function names, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name
`self-documenting-code`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
