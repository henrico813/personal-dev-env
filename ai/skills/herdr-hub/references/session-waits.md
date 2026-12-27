# Flag waits and session questions

Read this before you run `hub flag` or `hub unflag`, and when you
save, answer or end a session question, a question no card can hold.
Both kinds of wait are saved in one file on this PC, so `hub waiting`
prints them in every hub, also after a handoff or once the session's
tab closed. A wait outlives the hub and the run that saved it, so one
that another hub or run saved prints too. Paste and answer it as your
own, and read what its session asks before you end its flag wait.

## Contents

- [Flag a session](#flag-a-session)
- [End a flag wait](#end-a-flag-wait)
- [Save a session question](#save-a-session-question)
- [Answer or end a session question](#answer-or-end-a-session-question)

## Flag a session

- Flag a session that waits on the user when `hub waiting` prints no
  `tab <name>:` line with an age for it, such as `(go <name>, 3h)`, or
  when what that line names changed. A `tab` line with no age that
  does not end `(session gone)` is a `blocked` pane's newest line,
  not a saved wait, so flag that session too. Look first, since a
  session can save its own wait:
  `hub flag --why "<one line>"` with no name flags the session that runs
  it. Never flag a session for a question already saved under its name.
  When it also waits on something else, such as an approval in its pane,
  flag it for that.
- While a flagged session's card has an open question, `hub waiting`
  prints the question and no `tab` line for the session. Its flag
  wait stays saved, though no line shows it, so flag it once, not
  each turn. The `jq` command at the end of this page lists each
  saved wait, with a flag wait's ID as `flag:<name>`. Say in your
  own message what else it waits on, since the question's lines do
  not.
- `hub flag <name> --why "<one line>"` saves the line as a flag wait
  and prints `flagged <name>`. The sidebar then shows "needs you" in
  place of the session's state.
- It refuses a missing or blank `--why` with `flag needs --why`, and
  one with a line break.
- A second flag for one session replaces its line.
- With `--machine`, for a session on another machine, it sets the
  mark and saves no wait. Tell the user in your own words what that
  session waits on.
- A session whose card has an open question needs no flag: `hub status`
  shows it `flagged` until `hub answer` takes the question off.

## End a flag wait

`hub unflag <name> --why "<reason>"` ends the flag wait and prints
`unflagged <name>`. It clears the mark, unless the session is
`blocked` or has a saved session question. It refuses without
`--why`, ends no question, and works for a session that is gone. A
flag wait and its mark stay until this command ends the wait, so run
it in each of these cases:

- You have the user's answer for the session, which the user gave in
  your chat, such as "the plan is fine" for a session that flagged
  itself until the user read its plan. Send it with `hub send` first,
  then give the reason `answered`. An approval or a question shown in
  the session's pane stays the user's to answer there, as SKILL.md says.
- A `blocked` session works again, since the user answered in its
  pane. Its flag wait keeps its `tab` line and its mark: `hub status`
  shows the session `working` while it works and `flagged` again
  once it stops. So never wait for `flagged` to go. Each time
  `hub waiting` prints its `tab` line, read the session's newest
  lines, and once they show the answer arrived, give the reason
  `answered in its pane`.
- A flagged session asks nothing, the stale flag SKILL.md names. Give
  the reason `asks nothing`.

Do not run it yet for a flag wait whose line ends `(session gone)`, or
for a flagged session that handed off, whose wait stays under the old
name. The user may still owe the answer such a wait names, so this rule
comes before the stale flag above. Never end it with `asks nothing`.
Once the user says the thing it waits on is settled, give the reason
`settled`. When the user gave the answer in your chat, first send it
with `hub send` to the session that took over, or to no one if none did.

## Save a session question

- Write the question file as hub-brief.md's "A question file" shows.
  A session question needs the parts a card question needs.
- `hub ask --session <name> <question file>` prints
  `<name> asks '<title>' (wait sq:7)`, where `sq:7` is the wait's ID.
- It refuses a name Herdr does not list, with
  `no such session: <name>`, a file that lacks a part, and a title
  the session already asks.
- `hub waiting` then prints the question among the card questions, under
  a heading such as `**Q4. Deploy tonight? (docs-fix, asked DATE)**`.
  The name in the heading is a session, never a card key. Once that
  session is gone, `, session gone` follows its name.
- Past Q9, a held session question has one line under the `Held:`
  line, with its ID: `- sq:12 (docs-fix) Deploy tonight?`.
- When the saved waits cannot be read, `hub waiting` prints one
  `Session waits could not be read:` line and no card question.
  Paste the line as it is. Then tell the user the file's path,
  `~/.local/state/pde/hub/session-waits.json`, and that it needs a
  repair by hand. Never edit or delete the file yourself. `hub brief`
  does not read that file, so it still lists the card questions.

## Answer or end a session question

- For a reply key, such as `Q4A`, run `hub answer Q4 "A"` and show
  its echo line, as for a card question.
- For an answer to a question with no Q number, such as a held one,
  run `hub answer --wait <id> "<answer>"`.
- End a numbered question no one needs any more with
  `hub answer Q4 "moot: <why>"`, as for a card question. End one
  with no number with `hub answer --wait <id> --drop "<reason>"`.
- After each of these, send the answer or the reason to the session
  that asked, unless you asked the question yourself. A question the
  hub before you asked under its own name counts as your own. When
  the session that asked is gone, send the answer to no one.
- The wait's ID is in the line `hub ask --session` printed, and in a
  held question's line. For any other open question, read it from
  the file, which lists each flag wait too:

      jq -r '.waits[] | "\(.id) \(.session): \(.text)"' \
        ~/.local/state/pde/hub/session-waits.json
