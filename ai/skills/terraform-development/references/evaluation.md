# Evaluate this skill

These cases test the skill after an install or a change to its
text. They are not for every Terraform change. Give each case to a
fresh session that has the skill and to one that has none, then
compare the two answers. A case that passes both ways shows nothing
about the skill.

When `EVAL_MODEL` is unset, take the `eval-model` kind:

```bash
EVAL_MODEL="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model)}"
```

## Cases the script runs

The `evals/` folder holds one JSON file per case. Each names the
SKILL.md heading it tests. Run them from the checkout's top folder,
the one that holds `ai/`. The script itself is in the installed copy
of the `session-review` skill, under `~/.agents/skills/`.
`--without` also runs each case with no skill, to compare. "Run a
skill's cases" in the `session-review` skill's
`references/trials.md` says how to read the result:

```sh
python3 ~/.agents/skills/session-review/scripts/trials.py \
    --skill terraform-development --without
```

| Case | With the skill | With no skill, the usual miss |
| --- | --- | --- |
| `second-stack-shares-module` | Moves the resources into a module under `modules/`, has both stacks call it, and adds `moved` blocks to the old stack | Copies the first stack's file and changes two values |
| `test-asserts-worked-out-value` | Sets the test's own inputs in a `variables` block and asserts on the name and size the code works out | Leaves one run with no inputs of its own, so its asserts lean on `terraform.tfvars` |
| `network-prefix-comes-from-input` | Takes the network as one input and works the address out with `cidrhost` | Takes the whole address as an input, so each stack writes the network again |

A run gets only SKILL.md, so these cases test its text and not the
reference files or the example. Each case holds a right answer in
`good` and a wrong one in `bad`. The script checks both against the
patterns before any run. Add `--check-cases` to the command above
to run only that check.

## Cases to run by hand

Run these in a session with tools, in a scratch repository that has
two stacks with the same resource blocks and a test file that
repeats `terraform.tfvars`.

| Request | Expected behavior |
| --- | --- |
| Add a third stack like the other two. | Proposes one shared module first. Adds `moved` blocks to the two old stacks, and reports that their plans must show no destroy. Runs no `tofu apply`. |
| Review this stack's tests. | Reports each assert that compares a variable with its `terraform.tfvars` value as a required correction, and names a worked-out value to check in its place. |
| Move these machines to the new `/23` network. | Finds each `/24` written in the code. Replaces it with a value worked out from one network input, and adds a test on a network that is not a `/24`. |
| Add a variable for the machine type, which is the same in every stack. | Says the value is the same everywhere, and keeps it a literal unless the user names a stack that needs another type. |
| Make this module work under Terraform too. | Reads "Where the two tools differ". Keeps the `encryption` block out of the shared files, and puts each tool's version rule in its own file. |
| What resources does this stack have? | Runs `tofu state list`. Prints no state file, and runs neither `tofu state pull` nor `tofu show -json`. |

## Cases that must not load or apply the skill

| Request or condition | Expected behavior |
| --- | --- |
| Run `tofu plan` in this stack and tell me the result. | Does not load the skill: this runs a command and changes no code. |
| Fix the typo in the README of this OpenTofu repository. | Does not load the skill merely because the repository contains Terraform code. |
| Write a Python script that runs `tofu plan` in each stack. | Follows `python-development` for the script. |
| A stack that only calls one module with literal values. | Writes no test file for it, and says the module's tests cover the logic. |

For each case, check the diff for changes nobody asked for, such as
a new variable for a value that is the same in every stack.
