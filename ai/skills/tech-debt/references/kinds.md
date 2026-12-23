# Kinds of tech debt

Sort each live candidate into one of these nine kinds. The kind says
whether you may fix the debt alone or must ask the user. You fix alone
only where a program can check that the fix is right, such as a test
that now passes in an export or a command that now runs. Where the fix
is a choice between designs, the user chooses.

"Yes, small" means one cut that changes only what its kind names and
does not change how anyone calls a command. Ask when the fix needs
more than that.

| # | Kind | How to find it | Fix alone | Why |
| --- | --- | --- | --- | --- |
| 1 | Tests that need the full checkout or an installed program | Run the tests in an export and compare with the checkout; failing tests that repeat in sessions | Yes, small | The fix is a fixture, or a skip with its reason where what the test needs is absent |
| 2 | Command flags that differ inside one tool | Read each subcommand's `--help` and compare; argument errors that repeat in sessions | Help text only | Adding or changing a flag changes how others call the command |
| 3 | One fact kept in many lists | File pairs that change together in Git history | No | Choosing the one source is a design choice |
| 4 | Gates that fail on the default branch | Run each gate at least three times on the default branch | No | Loosening a gate is the user's call |
| 5 | Reference docs that restate code | Fix commits per doc; a doc paired with a source file | No | Whether to cut, generate or keep the doc is a choice |
| 6 | Commands in the repository's files that assume a name or a path | Error lines from the repository's code that repeat in sessions | Yes, small | The fix reads the value, such as a remote's name, instead of assuming it |
| 7 | Checks that refuse often | Error lines of one of the repository's checks that repeat in sessions | No | Only the user can say whether the rule is too strict |
| 8 | Overbuilt code | Review findings; code with one caller behind several layers | No | `review-plan` owns this when a change is reviewed |
| 9 | Dead code | `deadcode`, `vulture`, `cargo check` warnings | Yes, small | A program can check that nothing calls it |

## Notes on each kind

1. A test needs the full checkout when it runs `git`, reads a file
   outside its own package, or needs a program or model that is not
   always installed. Fix it with a fixture that builds what it needs.
   When that is not possible, make it skip, with its reason, only
   where what it needs is absent, as the Guardrails of SKILL.md
   allow.
2. You may make help text and error messages say what the command
   takes, in a pull request. Ask before you add, rename or remove a
   flag.
3. A pair is a candidate when most commits to one file also change
   the other. Read both files before you call them copies: a source
   file and its test change together and are not debt. Ask the user
   which file becomes the one source.
4. A gate is a check that blocks a merge. Run it at least three
   times on the default branch. One that fails there blocks work
   that did nothing wrong. Say in your question how often it failed
   and which fix you propose. Never change the gate yourself.
5. Ask the user whether to delete the doc, generate it from the
   code, or keep it.
6. Examples are a script that assumes a remote named `origin`, a
   tool run through a wrapper that is not installed, and a path that
   does not always exist. Read the value at run time, or pass the
   option the command needs. The command must be in a file of the
   repository. The same error from a command that an agent typed by
   hand is a workflow trap, which "Sort each candidate into a kind"
   in SKILL.md keeps out of the kinds.
7. A check that refuses is doing its job, so a high count alone is
   not debt. Ask the user when one message repeats in many sessions,
   since the rule may be too strict or its message too vague.
8. You find overbuilt code while you read the files of another
   candidate. Name it in the report and ask no question about it.
   Open no pull request for it, since simplifying code changes its
   design.
9. Remove dead code only after you searched for callers that the
   tool cannot see, as "Check that each candidate is still live" in
   SKILL.md says. Remove its tests and docs in the same pull
   request.
