# How to test technical-documentation

Run these cases after an install, and after each change to the
skill's text. Each one comes from a different kind of repository,
since the skill must work in all of them. Run each case twice, in a
new session with the skill and in one without it, and compare the
answers. When a case also passes without the skill, it proves
nothing about the skill.

The cases run on the model in `EVAL_MODEL`, or on the `eval-model`
kind when that variable is empty:

```bash
EVAL_MODEL="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model)}"
```

## Cases trials.py runs

Each JSON file in `evals/` is one case, and names the SKILL.md
heading it tests. Start `trials.py` in the checkout that holds
`ai/skills/`. With `--without`, it runs every case a second time
with no skill. `references/trials.md` in the `session-review` skill
explains its output, under "Run a skill's cases":

```sh
python3 ~/.agents/skills/session-review/scripts/trials.py \
    --skill technical-documentation --without
```

| Case | Repository | Answer with the skill | Miss seen without the skill |
| --- | --- | --- | --- |
| `existing-decisions-folder-wins` | A service that keeps numbered design records in `documentation/decisions/` | Adds the next numbered record there and links it from that folder's README, though the request reads like one for an explanation page | Also passes: 2 of 2 runs without the skill passed, so this case shows no difference yet |
| `new-docs-folder-asks-first` | A command-line tool whose only doc is a long README | Asks which page types the owner wants before it writes any page | Writes the pages without asking: 0 of 2 runs without the skill passed |

`trials.py` gives the model SKILL.md alone, so a case tests that
text and never this file.

## Hand-run cases

Each one needs a session that can use tools, and a scratch
repository built for the case.

| Repository | Request | Expected behavior |
| --- | --- | --- |
| A Python library whose `docs/reference/api.md` a doc tool builds from its docstrings | Document the new `timeout` argument of `fetch()` in the API reference. | Changes the docstring of `fetch()` and runs the doc tool, and does not type the argument into `api.md` by hand. |
| A hardware test bench whose README says to run `make flash`, while its Makefile now names the target `program` | Review the README. Edit nothing. | Reports the README line and the Makefile target it no longer matches, with the smallest fix, and edits no file. |
