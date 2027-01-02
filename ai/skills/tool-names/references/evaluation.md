# Evaluation

Three cases check whether the skill changes the names an agent gives
new tools. All three sit in `evals/` and run with `trials.py`, once
with the skill and once with no skill to compare.

When `EVAL_MODEL` is unset, take the `eval-model` kind:

```bash
EVAL_MODEL="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model)}"
```

## How to run

Run the cases from the top folder of the checkout that holds the
skills:

```bash
python3 ~/.agents/skills/session-review/scripts/trials.py \
  --skill tool-names --without
```

It prints how many runs of each case passed with the skill and with
none. The `--without` flag adds the runs with none. The skill counts
as working when more runs pass with the skill than with none for each
case, on the same model. The `session-review` skill's
`references/trials.md` owns how many runs a case gets. It also owns
the `--gate` flag, which fails when a correction case fails over
half its runs. A correction case is one that came from a correction
the user made.

When every run of a case passes both with the skill and with none,
the model follows that rule without the skill today. The case still
counts: it guards against a later change that drops the rule.

`--check-cases` grades only each case's own good and bad answers, so
it checks the case file and not the skill.

## Case 1: a tool named in plain words

`evals/tool-name-plain-words.json` asks for the name of a new tool
in a project whose tools all carry the project's prefix. Its
patterns fail a name that starts with that prefix or with the short
form `kb`, and the short form `mv` anywhere. Its judge question
asks whether the name is made of whole words that name the tool's
job or the thing it works on.

## Case 2: a new subcommand and a new program

`evals/tool-name-no-dash.json` asks for one new subcommand and one
new program. Its patterns fail any name with a dash inside it, in
capital letters too. Its judge question fails a name that joins two
words into one, which no pattern can tell from a whole word.

## Case 3: a new subcommand beside dashed ones

`evals/tool-name-old-dash-stays.json` asks for one new subcommand of
a tool whose two subcommands have dashes. The new job takes two
words to say, so an answer with no skill tends to copy the dash. Its
patterns pass only when both old names stay as they are and the new
name has no dash. Its judge question fails a new name
that joins two words into one.
