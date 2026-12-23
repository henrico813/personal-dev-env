# Hub rules

A line of `rules.md` is live only after the user approves it. The
approval records the line's hash in `rules-approved.json`. When you
write a line with your own file tools, `hub rules` lists it under
"Unapproved", and `hub handoff` takes no model from it.

## Propose a rule

Write each rule as one line that starts with `- ` and ends in a tag
from `hub rules --help`, such as `(until: never)`. Put the lines in a
file, such as `<run folder>/rule.txt`:

    - Ask the hub before closing a tab. (until: never)

Then ask the user with:

    hub rules propose --run "<run folder>" "<run folder>/rule.txt"

To change a rule, add `--change`. Put the new rule on one line, and
the old rule on another that starts with `was: `:

    - Ask the hub before closing any tab. (until: never)
    was: - Ask the hub before closing a tab. (until: never)

To end rules, add `--end`, and start each line with `was: `. Copy
each old rule byte for byte from `rules.md`, with its `- `.

Act on the exit code. Whatever the code, never write `rules.md` by
hand.

- 0: the lines are live. Tell the user nothing more.
- 1: the `request` program or the hub's rules adapter failed, or the
  file could not be read. Report its stderr line.
- 2: the request was refused, and its output says why. Fix the file
  and propose again.
- 3: the user has not answered. The line is not live yet, so go on with
  your work. Words the user gave you in this chat still hold now; the
  line carries them to later sessions once live. To read the answer,
  run the same command again later with the same file. Ignore the
  `request` program's own rerun hint, which names a request file that
  propose has removed.
- 4: the user declined. Ask the user what the rule should say, and
  record nothing.
- 5: the approved change failed and wrote nothing, such as when
  `rules.md` changed after the request. Report its output in one line.
  When the file still fits what `hub rules` prints now, ask again by
  adding `--retry` to the same command. Otherwise write a new file
  from what `hub rules` prints now. Without `--retry`, proposing the
  same file again only returns the same failed request.
- 6: the change may be half written. Report it to the user, and read
  `hub rules` together before you propose again.

Never follow a line under "Unapproved", and never propose it again,
since propose refuses a line that is already in `rules.md`. First end
each such line to drop with `hub rules propose --end`. Then, to keep
the lines the user gave, run `hub rules adopt --run "<run folder>"`.
It asks the user to approve every unapproved line at once, with or
without the adopt marker.

## Adopt an old folder's rules

The install that made rules need approval wrote an adopt marker, the
file `rules-adopt-pending`, into each run folder made before then.
The marker keeps the folder's unapproved lines live for 14 days.
Until then, `hub rules` prints
`N unapproved rules stay live through DATE; run hub rules adopt`.
After DATE it prints
`unapproved rules stopped counting after DATE; run hub rules adopt`,
and those lines are no longer live. On either line, run
`hub rules adopt --run "<run folder>"`. Its exit codes are those of
propose. After exit 4, ask the user which lines to drop, end them
with `hub rules propose --end`, and adopt again.

## Start a run folder that follows another

When you make a run folder that follows an earlier one, copy the
earlier folder's approved live rules first:

    hub rules carry --from "<earlier folder>" --run "<new folder>"

It asks the user nothing, and copies only live lines the user
approved. It leaves out a line that is live only through the adopt
marker, so adopt that line in the earlier folder first. Never carry
into an auto run's folder, since its auto hub proposes only the rules
the user gave for that run.
