---
name: behavior-focused-testing
description: Use when planning changes to, writing, updating, or reviewing automated tests, including proposed test diffs, regression tests, and test plans.
metadata:
  scope: personal
---

Behavior-focused testing

Protect software promises with the smallest clear, credible test suite. Follow the repository's framework and layout. Apply this workflow to the requested change, not an unsolicited suite-wide rewrite.

## 1. Establish the purpose

Read the requirements, production entry points, nearby tests, and repository instructions. Establish expected behavior independently of the implementation. Clarify consequential ambiguity; label tests that merely record current behavior as characterization tests.

Connect each test to the bigger picture:

Capability → Behavioral rule → Concrete scenario → Automated check

Example:

Safe firmware installation
→ Invalid images must not be written
→ Image has an invalid checksum
→ test_invalid_checksum_prevents_device_writes

Use behavior and examples to connect requirements to checks. BDD

Make the reason for the test clear from its name, visible inputs, and
assertions. Follow `self-documenting-code` for test comments,
docstrings, suite-level explanations, and naming a long test's steps
and the parts of its long conditions.

Prioritize high-impact hot spots: interfaces and error contracts, state transitions and invariants, data-model validation and persistence, and boundaries between systems or layers. Select relevant failure cases and boundary values rather than exhaustive combinations.

## 2. Test the production API without brittleness

Invoke the API actual consumers use, not private helpers. A component's supported API is sufficient; every test need not enter through the outermost CLI. Do not mock or reimplement the behavior under test. Prefer observable outputs and state over internal call sequences. Google

Choose the narrowest scope that credibly establishes the rule. Use integration tests where the risk concerns real adapters or cross-layer behavior. Identify which dependencies are real or replaced and what remains unverified. A fake does not establish real interoperability.

A fake for an external server must reproduce each response kind the
real server can return to that caller, such as a refusal with its
reason, a server error, a gateway error and a timeout. A fake that
only succeeds or drops the connection cannot test failure handling.

Avoid incidental formatting, internal object structure, test-order dependencies, shared mutable state, arbitrary sleeps, and uncontrolled time or randomness. Check interactions, ordering, and exact representations only when they are part of the externally visible behavior. Harmless internal refactors should not invalidate behavioral assertions. Google

## 3. Use meaningful names of seven words or fewer

Apply DAMP: Descriptive And Meaningful Phrases to names and test bodies. Google

Every test function name must contain at most seven words, including test or Test. Count snake_case and camelCase/PascalCase word boundaries; an acronym counts as one word. Do not evade the limit through obscure abbreviations or concatenation.

Default pattern: test_<subject>_<behavior>_when_<condition>. Omit
the condition or when when unnecessary. Preserve framework discovery
rules and language casing. An existing method–scenario–outcome
convention is acceptable within the limit. Microsoft pytest

Start each name with what is under test, as the code names it, such
as a function, type or input. Then say the result a user of that code
relies on, as in `test_parser_rejects_duplicate_keys`. Any prefix the
framework needs, such as `test_` or `Test`, comes first. Leave the
subject out only when the enclosing class, `describe` block, submodule
or test function names that one subject. A file or `mod tests` that
tests several things does not count. An action word such as `saving`
is not a subject unless the code uses it as a name.

test_invalid_checksum_prevents_device_writes
test_client_retries_when_connection_times_out
test_save_preserves_model_fields
TestSavePreservesModelFields

Name the expected behavior, not merely the input or method. Avoid vague names such as test_error and test_save. Use module or class context to avoid repetition while keeping failure reports understandable. Put additional scenario detail in the body.

Group tests as nearby test files do, by the component or feature under
test, such as a pytest `Test<Subject>` class, a JavaScript `describe`
block or a Rust submodule. Keep tests flat where nearby files do.

When reviewing tests, flag as a required correction any test that
checks a behavior its name does not state. When writing or fixing
tests, split or rename it.

## 4. Write only tests worth keeping

Write the minimal amount of tests possible in order to verify the behavior that we are creating features for. Tests support the feature work; they are not the main work. Spend test effort where a bug is likely or would cause real harm.

A low-value test checks for a bug that is unlikely or would do little harm. Do not write or request one, especially when it needs complex setup. Common examples:

- Checking that code does not do something it was never meant to do, such as retry, unless a requirement says it must not.
- Checking an error the code only passes along unchanged.
- Checking an input check in an internal function whose callers already pass valid values. Do not add such checks just to test them.
- Repeating what end-to-end or hardware tests already cover.

Before writing a test, name the bug it would catch and why that bug is
likely or costly. If you cannot, skip the test.

If an existing test is low value, point it out. Delete a test only
when either:

- a reviewer's finding, such as one from the review in section 5,
  names the test and either names another test that still covers the
  same behavior or says why that behavior needs no test
- you checked the other tests yourself and name the test that still
  covers the same behavior

A test deleted on a guess leaves its bug uncaught, with nothing in
the suite to show it. When a reviewer's finding gives neither a
covering test nor a reason, keep the test until you check the
coverage yourself and name the covering test, or ask the reviewer
for one.

When reviewing tests or a test plan, flag each low-value test as a
required correction. Name the test that still covers its behavior,
or say why that behavior needs no test. Do not ask for extra cases
unless each one catches a likely or costly bug.

Prefer one clear test with 80% coverage over six tests with 90% when the extra cases add little protection. This is a maintenance preference, not an 80% target. Add cases for distinct, important risks. Never drop critical checks or merge unrelated behaviors merely to reduce the count.

Check one coherent behavior per test, potentially with several assertions. Do not require one test per production function. Google

Separate Arrange → Act → Assert with whitespace. Keep decisive inputs and expected results visible; do not calculate expectations by duplicating production logic. Microsoft

Prefer understandable tests over code reuse. Allow duplication when it improves readability. Helpers and fixtures should hide irrelevant construction work, not the facts explaining the outcome. Google

Use tables or parametrization when cases share setup and assertion logic. Give cases meaningful IDs, such as missing-version. Split tables that accumulate case-specific branches, callbacks, or conditional assertions. Parameterization reduces repetition, not the number of scenarios. Uber pytest

## 5. Verify and report

Run relevant tests and inspect collection, names, and failures. For a regression, demonstrate failure before the fix and success afterward when practical. Never weaken assertions or change expectations merely to get a passing suite; establish the intended behavior first.

After writing tests, have a new subagent review them:

- Pick its model with `model-routing`'s script, as a `test-review`
  job. When the risky-review rule in review-plan's Step 3 calls the
  change risky, use `risky-review` instead:

  ```sh
  python3 ~/.agents/skills/model-routing/scripts/pde_route.py test-review --start <start>
  python3 ~/.agents/skills/model-routing/scripts/pde_route.py risky-review --start <start>
  ```

- Give it only the new tests, the code they test, the paths of the
  other tests of that code, the task, the naming-mismatch rule in
  section 3, and the low-value rules in section 4. It reads those
  other tests to name one that still covers a behavior.
- It lists each low-value test to delete, with the test that still
  covers its behavior or the reason that behavior needs no test, and
  each misnamed test to split or rename, with a one-line reason. It
  does not suggest new tests unless required behavior is untested.
- Delete each low-value test it lists with a covering test or a
  reason, split or rename the misnamed ones, keep required behavior,
  and rerun the tests.
- If you cannot start a subagent, review the tests yourself and say so.

Check that names meet the seven-word limit and important risks remain
covered. Report the protected behavior, test scope and limitations,
commands and results, and what the review removed. State when tests
could not run. Claim coverage percentages only when measured.

References

The seven-word cap and 80%/90% tradeoff are project policies, not universal rules from these guides. Consult references when clarification is needed; routine use does not require browsing.

Software Engineering at Google, Chapter 12: production APIs, behavior, brittleness, and DAMP.

Uber Go Style Guide: Test Tables: readable tables without unnecessary complexity.

Microsoft: Unit testing best practices: naming and Arrange–Act–Assert.

Dan North: Introducing BDD: connect requirements, behavior, and examples.

pytest: Good Integration Practices and parametrization: discovery, organization, and case IDs.

Skill structure and trigger descriptions follow Anthropic's skill-building guide, OpenAI's skills overview, and Claude's authoring practices.

[references/evaluation.md](references/evaluation.md): read only when
testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above.
When the user corrects how you plan, write or review tests, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name
`behavior-focused-testing`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
