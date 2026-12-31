---
name: herdr-handoff
description: Hands part or all of a session's work to a new agent
  session in a new Herdr tab or workspace.
  A handoff file carries everything
  the new session needs, since it starts with no earlier context. Use
  when the user asks to hand work off to a new session, to start a new
  session in a new Herdr workspace, or to move work out because it is
  independent or this session's context is full. Also use when the
  user asks to prepare long, repetitive work for a cheaper or local
  model. For a subagent whose work the session reviews, use delegate.
metadata:
  pde-workflow: "true"
  scope: personal
---

# Herdr Handoff

Herdr is a terminal workspace manager with workspaces, tabs and panes,
and a `herdr` CLI that starts and watches coding agents. This skill
covers handing work to a new agent session in a new Herdr tab or
workspace. The new session remembers nothing of this one, so a
handoff file gives it everything it needs.

For command syntax, read Herdr's own skill with `herdr --skill`, but
only after the check in step 1 of Start the session passes. The
installed binary is the authority, so check `herdr <group> --help`
rather than trusting the examples here.

## When to hand off

- The user asks for it.
- `hub watch` asks for it. Follow Hand off when hub watch asks.
- Part of the work is independent of yours and can run alongside it.
- `pde-context`, which prints your session's context size, says you
  are above the handoff level. Context Size in `ai/AGENTS.md` says
  when to run it.

When neither the user nor `hub watch` asked, propose the handoff and
wait for a yes. Herdr's skill says to create a workspace or tab only
on request; here that means when the user or `hub watch` asks.

## Hand off when hub watch asks

`hub watch`, run on each PC outside every chat, types an ask into
your idle pane once your context passes 150k tokens, if you run in
OpenCode and are not a hub. It asks again at each 20k more, in case
you missed one. Hand off at once with no yes, as each turn past the
limit costs more and the user may not be watching:

1. Write the handoff file as Write the handoff file says.
2. Name the new session after yours: raise the last number of your
   name by one when it ends in a number, or add `-2` when it ends
   with no number, so `demo-007-impl` becomes `demo-007-impl-2`
   and `demo-007-impl-2` becomes `demo-007-impl-3`.
3. Start it in a new tab beside yours, on your model and reasoning
   effort, as `model-routing` says for a successor. `<folder>` is the
   run folder your handoff names, else `~/.local/state/pde/handoffs`.
   Always pass `--run`, since without it `hub launch` may take the
   folder of a hub you do not work for:

       hub launch <new name> <handoff path> --successor --run <folder>

4. When a hub runs, report the new name and the handoff path with
   `hub report`, as the handoff you were started from says.
5. End your turn with one line that names the new session and its
   handoff. On a card, `hub clean` closes your tab once the new
   session works on the card.

Just end your turn instead when you already started a successor,
your work is done, or your card is done or dropped. When your
brief or a skill you follow says what to do near your context limit,
as an auto run's worker brief does, do that instead.

## Prepare the work for a cheaper model

Use this part only when the user asks to prepare long, repetitive
work for a cheaper model. A review that repeats one check for each of
many tickets is such work. Such work runs on the cheap model, as
`model-routing` picks. Follow
[references/cheaper-model.md](references/cheaper-model.md) before you
write the handoff file. That page moves the judgment, facts and tool
steps out of this conversation into the work's own log, so the cheap
model can run the loop from them.

## Hand a local job to a worker

A local job is a job that `model-routing` gives the local model, such
as the merge that herdr-hub hands to a merge worker. Its worker gets
only a brief. Follow these steps instead of the sections from Write
the handoff file through Tell the user:

1. Save the handoff file as step 1 of Write the handoff file says. It
   holds only the brief that `model-routing` says to write for the
   job. It holds no secret.
2. Start the worker as steps 1 to 4 of Start the session say, with
   kind `opencode`, `--model` set to the local model, as
   `model-routing` picks, and `--auto`. Send it the prompt "Read
   <path> and follow it." with the command in step 5 there. When a
   hub runs, make its tab in the hub's workspace, which
   `herdr agent get <hub>` prints in `.result.agent.workspace_id`.
   It needs no `HUB_RUN`, since it runs no `hub` command. Never start
   it with `hub launch`: it writes no report, and `hub watch` prods an
   idle worker that owes one.
3. Wait in the background with
   `herdr agent wait <name> --until idle --until done --until blocked`.
   Do this even when a hub runs, since `hub next` does not wake when
   a local worker finishes. When the wait returns at `blocked`, tell
   the user. Then wait again with only `--until idle --until done`.
4. Check the result yourself, as `model-routing` says. Never take the
   result from `hub read` or the worker's reply. When the check
   fails, retry the worker as that skill says.
5. Add no card note, and send the user no handoff message. Hand the
   checked result to the skill that owns the job, as `model-routing`
   says. The skill that owns the job also says when to close the
   worker's tab.

## Write the handoff file

Write no handoff file for a todo card that a hub starts, since
`hub start` writes it from the card, as The sessions of
[herdr-hub](../herdr-hub/SKILL.md) says. To read the handoff such a
card would get, run `hub start <KEY> --dry-run`, which starts
nothing. Write every other handoff by hand, as the steps below say.
`herdr-hub`'s
[start-workers.md](../herdr-hub/references/start-workers.md) lists
them, and says when a dry run prints no handoff.

1. Save it as `~/.local/state/pde/handoffs/<date>-<slug>.md`, such as
   `20261101-design-process.md`. Get the date with `date +%Y%m%d`.
   Never put it in the repository, a pull request or the vault.
2. Use the sections and order in
   [references/handoff-template.md](references/handoff-template.md).
3. Copy into it every result that lives only in this conversation,
   such as subagent reports and review findings. The new session
   cannot see them, so they are lost otherwise.
   When the handoff pauses the work and no session takes it now, also
   list each uncommitted file, unpushed branch and worktree you
   leave. Leave the files as they are. When this session works for a
   hub, first run `hub inbox <your agent name>` and copy every message
   it prints into the handoff, since no one sends those messages
   again.
4. Copy each question waiting on the user into every handoff, word
   for word as it was first asked, with where the user may answer
   it. The user knows a question by those words, and new words read
   as a new question. Do not copy a wait saved with `hub flag --why`,
   or a question saved with `hub ask`, since the new session reads a
   card's question from the card, and `hub waiting` lists the others
   in its hub. A hub copies no question at all, as
   `references/hand-off-hub.md` of the `herdr-hub` skill says, since
   `hub waiting` still lists each saved one in the new hub. A session
   that works for a hub does not copy the words of a question its hub
   holds: its handoff names that question by its title, and says the
   hub holds it and sends the answer. Before you copy a question,
   check it as the items below say, so the handoff carries no
   question the user already settled:
   - Check each place the user may have answered it: your chat, each
     session pane where the question says the user may answer, and
     the card's Decisions. When you are a hub or work for one, also
     check each place that "Questions for the user" in the
     `herdr-hub` skill lists.
   - Move a question the user answered or made moot to "What the user
     decided". A plain reply can settle a question too; "Questions
     for the user" in the `herdr-hub` skill lists the kinds. Give the
     answer, or what made it moot, where the user gave it, and its Q
     number, such as "(Q3)". A Q number stays with its question until
     its batch ends, as "Question numbers" in `status-updates` says.
     The template tells the new session not to reuse it before then.
     For a question on a card, give its card key and its card number
     from `card show`, such as "(DEMO-516 Q3)". Never give the
     question number `hub waiting` shows, since it goes to another
     question once its batch ends.
   - Under each open question, add one line that names your session
     and says where you looked and when, such as `Open: no answer in
     hub-3's chat, worker api-7's pane or the card's Decisions at
     2026-03-04 09:15`. Without that line, the new session cannot
     tell a question never answered from one answered where no one
     looked.

   The new session checks each question again before it asks, as
   the template says, since the user may answer in another session's
   pane after you write the handoff.
5. Never write a secret into it. Name where the secret lives instead,
   such as a sops file the new session reads with `pde-sops-peek`.
6. Reread it as a reader with no earlier context. Explain each label
   and use absolute paths.
7. Name each skill the work needs with the step that needs it, such
   as "Load `pull-request` before you open the PR." Keep the user's
   own name for the job beside its skill, such as "session review (load
   `session-review`)", so the new session matches what the user calls
   it. Name a skill to
   load at the start only when the first step needs it, since every
   loaded skill is re-read on each turn.

## Split ownership

- Two sessions never edit the same file, branch or worktree at once.
  When both need one file, split the file first, or run the sessions
  one after the other.
- The handoff lists the exact files the new session may read and the
  files it may edit, such as "Edit only docs/restore.md. Read
  src/restore.rs." A folder or a phrase such as "the docs" is not a
  list.
- The handoff names which session owns each one, and when ownership
  moves, such as "Do not edit the design until the other session says
  its new section is done."
- If the project has a tracking page, such as a roadmap note, record
  the ownership change there too.
- After the handoff, stop changing what you handed over.
- When ownership moves later, tell the user. Tell the new session,
  and the hub when one runs, with `hub send`, as Send to a session of
  [herdr-hub](../herdr-hub/SKILL.md) says. When a hub runs, messages
  queue, so a held message needs no deleting or resending; the hub's
  `hub next` sends it later. Without a hub, nothing sends a held
  message, and every later message waits behind it. So first wait in
  the background with
  `herdr agent wait <name> --until idle --until done`, then run
  `hub send` with the handoff folder as its run folder. If it prints
  `held`, the user is in the pane. Delete the `.held` file under
  `<handoff folder>/sends/` and try again later.
- The handoff tells the new session to write progress-only news, such
  as "rehearsal passed", to its own status file. It names a report
  file, `report-<name>.md` in this session's run folder or the
  handoff folder, for a question, a blocker, or finished work this
  session waits on, such as a PR opening. The new session writes it
  with `hub report --run "<folder>" <file>`, as the template does.
  `hub` fills in <name> itself and replaces that file whole. Then
  the new session ends its turn. It never prompts this session and
  never waits for the user in its own pane.
- When this session keeps nothing and no hub runs, the handoff names
  no report file. The new session asks the user in its own pane.
- Learn of a report with one background command:

      herdr agent wait <name> --until idle --until done \
        --until blocked

  When it returns at `blocked`, tell the user. Otherwise read the
  report with `hub read --run "<folder>" <name>`, the folder that
  holds the report, which prints it and renames it. It exits 3 when
  there is no report, which means no news. Never start it on a
  session that is already `idle` or `done`, since it returns at once. After it returns at `blocked`,
  wait with only `--until idle` and `--until done`. A hub learns of
  reports with `hub next` instead, as Wake on news of herdr-hub says.
- A question in the new session's report is yours to answer. An
  approval or question shown in its own pane while it is `blocked`
  stays the user's.

## Start the session

When a hub runs, a worker that reports to it starts with `hub start`
or `hub launch` instead, as The sessions of
[herdr-hub](../herdr-hub/SKILL.md) and Hand off when hub watch asks
say.

1. Check that you run inside Herdr with `test "${HERDR_ENV:-}" = 1`.
   If it fails, run no `herdr` command, not even `--help`. Tell the
   user you are not inside Herdr. Give them the handoff path and the
   short prompt from step 5, to paste into a new session they start.
   Give them no `herdr` commands, which are too long to type on a
   phone.
2. Find your own agent kind in `.result.agent.agent` of
   `herdr agent get "$HERDR_PANE_ID"`. Start the kind the user names,
   or else your own. If that command fails, or the kind is not in the
   list `herdr agent start --help` prints, ask the user which kind to
   start.
3. Create the new session's place, and read its pane from
   `.result.root_pane.pane_id`. `--no-focus` keeps the user's screen
   where it was while the session starts.

   Without a hub, when this session keeps nothing, make a tab on this
   machine in this session's workspace, read from
   `$HERDR_WORKSPACE_ID`, unless the user asks for a new workspace. A
   tab here adds no workspace to the user's sidebar.

   Never make a tab or pane in the workspace labelled `desk`. It is
   the user's own. Make a new workspace instead.

   Give a tab and its agent the same short name, such as `docs-p2`:

       herdr tab create --no-focus --workspace <workspace> \
         --label <name> --cwd <the folder the new session works in>

   Otherwise, without a hub, make a new workspace, such as for a
   card's worker or a session that works beside this one:

       herdr workspace create --no-focus --label <label> \
         --cwd <the folder the new session works in>

4. Start the agent. Its name must match `[a-z][a-z0-9_-]{0,31}` and
   be unique among live agents:

       herdr agent start <name> --kind <kind> --pane <pane> \
         --timeout 90000 > <start log>

   Send its output to a start log beside the handoff file, such as
   `~/.local/state/pde/handoffs/<name>-start.log`, and confirm the
   agent exists with `herdr agent get <name>` before prompting it,
   since a cut-off start may not have started the agent.

   For OpenCode, add `-- --auto` before `>`, so the new session
   approves its own tool permissions instead of stopping at each one.
   Check that `.result.argv` in the start log includes `--auto`. If it
   does not, tell the user the session will stop at permission
   prompts. `--auto` still obeys rules that deny a command, and a
   pull request write still waits for the user through
   `pde-gh-write`.

   For Antigravity, Google's coding agent, whose kind is `agy`, end the
   command with these flags. Replace `<folder>` with what `realpath`
   prints for the `--cwd` folder of step 3, since Antigravity matches
   trusted folders by their real path:

       -- --dangerously-skip-permissions \
         --settings '{"trustedWorkspaces":["<folder>"]}'

   `--dangerously-skip-permissions` skips every tool permission prompt,
   file deletes included, so the session does not stall waiting for the
   user. The user chose this for every agy session an agent starts,
   since agy otherwise stops at each command. A pull request write still
   waits for the user through `pde-gh-write`. Antigravity asks whether
   to trust each folder it has not opened, such as a new worktree.
   `--settings` trusts `<folder>` for this session only, and leaves
   Antigravity's saved settings unchanged. Check that `.result.argv` in
   the reply holds both flags. If one is missing, tell the user the
   session will stop at a prompt.

   For every other kind, give no approval flag unless the user names
   one.

   To choose a model, pass the agent's own model flag after `--`.
   For OpenCode, put `--model <provider>/<model>` first, as in
   `-- --model <provider>/<model> --auto`. Pick the model by the
   `model-routing` skill. PDE's `opencode` launcher makes a session on
   that model and opens it. When the name is not in `opencode models`,
   the launcher prints close names and exits, so the start fails. Read
   those names with `herdr pane read <pane>`. Without `--model`,
   OpenCode uses the `model` set in `~/.config/opencode/opencode.json`.
   For `agy`, pick by `model-routing` with `--start agy-cli`, and
   put the printed name after `--` as `--model <name>`, such as
   `claude-opus-5-5-low`. `hub launch --harness agy` picks itself.

   Give the session a title, so the user finds it by typing the
   agent's name into the program's session search. Without one, the
   program makes a title from the first prompt, and a search for the
   name finds nothing. The title is the name and then a few words on
   the work, as in `docs-p2 approvals file`. Take the words from the
   start of the work's card title. Without a card, take them from the
   handoff's heading, less a leading `Handoff:`, or say the job in
   your own words when the file has no heading. Write the title in
   single quotes, and leave apostrophes, quote marks and backticks
   out of its words. An apostrophe would end the single quotes, and
   inside double quotes your shell would run any command between
   backticks. Pass the title after `--`, by the agent's own flag:

   - OpenCode: `--title '<title>'` before `--auto`, as in
     `-- --model <provider>/<model> --title '<title>' --auto`. PDE's
     `opencode` launcher reads `--title` only before OpenCode's own
     flags, and makes the session with that title.
   - Pi: `--name '<title>'`, as in `-- --name '<title>'`.
   - Claude Code: `-n '<title>'`, as in `-- -n '<title>'`.
   - The `agy` kind has no such flag. After the start and before
     step 5, send the title as a prompt of its own:

         herdr agent prompt <name> '/rename <title>'

   - Any other kind: the flag that its program's `--help` gives for
     a session's name. When it has none, give no title.

   A session that `hub` starts, such as with `hub launch`, gets its
   title from `hub`.
5. Send a short prompt that points to the file, such as "Read the
   handoff at <path> and follow it. Load each skill it names when it
   says. Start by <step>. Do not edit <file> yet." Keep the brief in the
   file, since a file can be reread after compaction and a long
   pasted prompt is hard to check:

       herdr agent prompt <name> "<prompt>" --wait \
         --until working --until blocked --timeout 30000

   Plain `--wait` waits until the agent finishes, so a long handoff
   runs past the timeout.
6. Read the state in `herdr agent get <name>`:
   - `working` means it started.
   - `idle` or `done` means it already finished. Read its reply with
     `herdr agent read <name> --source recent-unwrapped --lines 80`.
   - `blocked` means it waits at an approval or a question. Those
     belong to the user, so never answer them; tell the user instead.

   For a local session where the user will chat directly (unlike a
   background worker or a `--machine` session), move the user's view to
   its tab once it is running with `herdr tab focus <tab_id>`, using
   `.result.agent.tab_id` from `herdr agent get <name>`.

If a step times out or stalls, read `herdr agent get` and
`herdr agent read` before trying again, since the prompt may have
arrived.

To start the session on another saved machine, add
`--machine <label>` right after `herdr` in the commands of steps 3 to
6, with the label from `herdr machine list`. First copy the handoff
file to the same path on that machine, since a remote session cannot
read a local path. The remote `--cwd` must be an absolute path or
start with `~/`. Read pane IDs from that machine's replies. A remote
session cannot be a tab in a local workspace, so make it a new
workspace on that machine. An OpenCode session there without `--auto`
may ask to access the handoff folder first. Tell the user so, since
that approval is theirs to give. When the machine's data must stay on
it, the handoff asks for counts and pass or fail results in reports,
never lists of names or file contents.

## Record the handoff on its card

When the work has a kanban card, record the handoff on the card with
the `card` command. For a `card` command or flag this skill does not
show, run `card --help` or `card <command> --help` for its arguments
or flags. Do not guess; a wrong flag fails or writes the wrong card.

- When a new session takes the work, once it works, add a Log note
  with the handoff file's path, then link the new session. Skip
  `card link` for `agy`. It reads the session's ID from Herdr, and
  `herdr agent get` reports none for `agy`, so the link would fail.

      card note <KEY> "Handoff <handoff path>"
      card link <KEY> --session <name>

- When the work pauses with a handoff and no session takes it now,
  move the card from active back to todo with a note that names the
  handoff:

      card move <KEY> todo --why "Paused; handoff <handoff path>"

  Only the user takes an `in-review` card back to `todo`, with
  `card move --user`, which goes through `active`. Leave it in
  `in-review`, with only a note that names the handoff:

      card note <KEY> "Paused; handoff <handoff path>"

  Keep the words `Paused; handoff` in either note, since `hub start`
  looks for them.

## Tell the user

Write the message by the `status-updates` skill. Give:

- the workspace or tab label and the agent name
- the handoff file path
- the model the new session runs, and that the user can pick another
  in that session
- what the new session does first, and what it waits on
- what this session keeps. When the whole job moves, say this session
  keeps nothing and stops. In that case, when the new session is in a
  tab of this workspace, also say the user can close this session's
  tab. Then stop.

[references/example.md](references/example.md) shows a real handoff,
from the brief to the message. Read
[references/evaluation.md](references/evaluation.md) only when testing
or revising this skill.

## Final checks

- You wrote no handoff file by hand for a todo card that a hub
  starts.
- A local job passed `model-routing`'s check, or you reported it as
  that skill says. Of the checks below, only the first two, and
  the `--auto`, `agy` flag and title checks, apply to it.
- The handoff file is outside the repository, any pull request and
  the vault.
- It holds no secret.
- It explains every label, and every path in it is absolute.
- It names which session owns each file, branch and worktree.
- It lists the exact files the new session may read and may edit.
- An OpenCode session started with `--auto` in `.result.argv`.
- An `agy` session started with `--dangerously-skip-permissions` and
  `--settings` holding its folder's real path in `.result.argv`.
- A session you started with `herdr agent start` has a title that
  begins with its agent name. Its title flag is in `.result.argv`,
  or for `agy` you sent `/rename`. A kind with no way to take a
  title needs none.
- It names the new session's report file, unless this session keeps
  nothing and no hub runs.
- The new agent was seen `working`, or `idle` or `done` after
  finishing.
- The message to the user names the workspace or tab, the agent, the
  handoff file and the model, or is the one line that Hand off when
  hub watch asks gives.
- Without a hub, when this session keeps nothing, the new session is
  in a tab of this workspace, unless the user asked for a new one or
  it runs on another machine.
- When a hub runs, the handoff says the new session sends a pull
  request edit request only after the hub says the user reviewed that
  pull request. It sends a merge request only after the hub says the
  user asked to merge it, as `ai/AGENTS.md` says.
- When the work has a card, the card has the handoff's Log note and
  the new session, or is back in todo with a note naming the handoff.
  For an `agy` session, the card has the Log note and no link.
- When `hub watch` asked, you passed `--run` to `hub launch` and,
  when a hub runs, reported the new name.

## Rules

- Start a new Herdr session, never a subagent; a subagent cannot be
  watched in its own tab or outlive this session.
- Use the `herdr` CLI, not a harness plugin, so this works in any
  agent.
- Never close the new session's workspace, tab or agent. When a hub
  runs, the new session never closes its own tab; the hub closes or
  parks it, as Cleanup of herdr-hub says. After a handoff that pauses
  its card, the hub closes it once it has read that report. Otherwise
  they belong to the user.
- Never answer an approval or question shown in the new agent's
  pane. Answer only what it writes in its report.
- Filter `herdr agent list` with `jq`, and never print the whole
  list. It adds thousands of tokens that every later turn re-reads.

      herdr agent list | jq -r '.result.agents[] |
        select(.name) | "\(.name) \(.agent_status)"'

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above,
except that you still never answer an approval or question shown in
the new agent's pane. When the
user corrects how you write a handoff, start the new session or split
ownership, follow [skill-fix](../skill-fix/SKILL.md) with the skill name
`herdr-handoff`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
