# Hub rules

A line of `rules.md` is live only after the user approves it, except
in an older run folder, as The adopt marker says. The approval
records the line's hash in `rules-approved.json`. A line written
with your own file tools prints under `Unapproved` in `hub rules`,
and `hub handoff` takes no model from it. Follow only live rules,
and never write `rules.md` by hand.

Read the numbers from `hub rules --run "<run folder>"` first. The
numbers count live rules only, in file order. An unapproved rule
takes no number.

## Add, change and end a rule

Add a rule with the text, no leading `- `, and a tag from
`hub rules --help`, such as `(until: never)`:

    hub rules add --run "<run folder>" "keep app logs for a day (until: never)"

Write the rule in the user's exact words, and add only its tag,
since a rule in your own words can change what it means. A list of
topics, such as things to check, is not a rule, so add no rule from
one.

Change live rule N, or end it:

    hub rules change --run "<run folder>" N "new text (until: never)"
    hub rules end --run "<run folder>" N

Each asks the user first, in the Herdr popup or on the phone. The
rule changes only after a yes. Act on the exit code:

- 0: the change is written. Tell the user nothing more.
- 1: the approval program failed. Ask the user to run
  `pde-installer install`, then run the same command again.
- 2: the change was refused and the user was asked nothing. Fix
  what the line names, then run it again.
- 3: the user has not answered. Go on with your work. Run the same
  command again later to read the answer.
- 4: the user said no, and no rule changed. Run it again only when
  the user asks for the change.
- 5: the write failed and changed no file. Run `hub rules` to read
  the rules as they are now, then run the same command with
  `--retry`, which asks the user again.
- 6: the write was cut off. Ask the user to check `rules.md` and
  `rules-archive.md` by hand, then run `hub rules import` with no
  RUN, which asks the user once to approve every rule with no hash.

## Approve unapproved rules

`hub rules import` with no RUN asks the user once to approve every
rule `rules.md` holds with no hash, such as one written by hand. The
yes changes no line of `rules.md` and removes
`rules-adopt-pending`, since the hashes now keep those rules live.
Its exit codes are the ones above.

Never follow a line under `Unapproved`. A declined rule stays
unapproved and keeps no number, so `hub rules end` cannot take it
out. Ask the user to delete the line by hand when they want it gone.

## The adopt marker

The installer wrote the file `rules-adopt-pending` into each run
folder made before approval began. It holds `{"until": DATE}`.
Through DATE, unapproved lines stay live, and `hub rules` prints

    N unapproved rules stay live through DATE; run hub rules import

After DATE, they stop counting, and it prints

    unapproved rules stopped counting after DATE; run hub rules import

On either line, run `hub rules import` with no RUN. After exit 4,
ask the user to delete by hand each line they do not want, since no
command drops an unapproved line. Then run `hub rules import` again.

## Start a run folder that follows another

Copy an earlier folder's approved live rules first:

    hub rules import --run "<new folder>" "<earlier folder>"

It asks the user nothing, and copies only live rules the user
approved there. It leaves out a rule live only through the adopt
marker, so run `hub rules import` with no RUN in the earlier folder
first. Never import into an auto run's folder, since its auto hub
adds only the rules the user gave for that run.
