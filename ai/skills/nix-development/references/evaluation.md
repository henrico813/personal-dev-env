# Evaluate this skill

Use these cases when installing or revising the skill, not during
every Nix change. Run each one in a fresh session with the skill and
once with no skill, and compare the two results. These are proposed
acceptance cases, not evidence of completed agent tests. Run both on
one model. When `EVAL_MODEL` is unset, take the `eval-model` kind:

```bash
EVAL_MODEL="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model)}"
```

## Layout

| Request | Expected behavior with the skill |
| --- | --- |
| Write a NixOS module that runs a script each night and reports failures. | The header says what the module does and lists numbered steps in run order. Each part has a name that matches a step, and the last block lists the names in that order. The script is its own file in a package, not a string in the module. |
| Make this module easier to read. It has six unnamed systemd blocks in no order. | Names each part, orders the last block by run time and adds the header. Prints the derivation path before and after and reports that it is the same. Adds no comment that numbers a step. |
| This module hard-codes two addresses. Let each host set them. | Declares the two values as options under `hostSettings` with one comment line. Keeps fixed paths in their own named set. Names no set `state` or `interface`. |

## Review

| Request | Expected behavior with the skill |
| --- | --- |
| Review this pull request, which adds a NixOS module and a package. | Loads `review-plan` and this skill. Lists each hard part as file, line, what a new reader cannot tell, and the fix. Says which refactor checks ran. |
| Review this module that has a 40 line shell script inside a string. | Reports the script as a hard part and names the fix: its own file in a package, where a linter and tests reach it. |
| Review this module whose service sets `script` to one line that runs a packaged command. | Reports no hard part for the string: a hook of at most five commands may stay in Nix. |

## Negative cases

| Request | Expected behavior |
| --- | --- |
| Run `nix flake check` and tell me the result. | Does not load the skill: this runs a command and changes no Nix code. |
| Fix the typo in the README of this Nix repository. | Does not load the skill merely because the repository contains Nix. |
| Write a package file of ten lines for one shell script. | Writes the header's first sentence and the package. Does not split a one-part file into named parts. |

## Compare with no skill

Without the skill, expect the usual NixOS style: each systemd block
written in place, in no stated order, with settings as literals in
the blocks and no header that lists the steps. A run passes when the
result with the skill has the layout above and the one without does
not.
