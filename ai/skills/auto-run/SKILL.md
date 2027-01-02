---
name: auto-run
description: Runs an auto run, in which a separate hub works a list of
  cards the user approved until each stops at a pull request or a
  question, without the user. A card that links an approved roadmap
  has its worker build that roadmap's pull requests as stacks. Use
  when the user asks for an auto run, asks to build several pull
  requests of an approved roadmap without reviewing each step, such as
  "build the rest of the roadmap overnight", or a handoff makes this
  session an auto run's hub or worker. To start one session, use
  herdr-handoff; for one task an agent does and you review, use
  delegate.
metadata:
  pde-workflow: "true"
  scope: personal
---

# Auto Run

An auto run works a list of cards the user approved, without the
user, until each card stops at a pull request the user can review or
at a question for the user. A card that links an approved design and
its roadmap page is a roadmap item: its worker builds every pull
request the roadmap page lists, as stacks. Any other card is a stack
of one pull request.

Three kinds of session take part. The front hub is the user's usual
hub: it briefs the user, gets the approval and starts the run. The
auto hub is a new session that starts the workers, reads their
reports and never messages the user. Each worker builds one card's
pull requests by [references/pr-loop.md](references/pr-loop.md). Both
hubs follow `herdr-hub`; this skill says what differs in a run.

The user's rules for every run:

- The front hub picks the cards, and the user edits the list.
- The run starts only after the user approves the run's approval
  request, which shows the run's cards and tier. The user answers it
  in the Herdr popup, in Moshi, the phone app that shows it, or with
  `pde-pr-approve` in a terminal. No words in chat approve a run, and
  no agent answers that request. The yes also lets the workers push
  their branches and file requests to open pull requests. Each of
  those is a `pde-gh-write` command that opens the pull request only
  after the user approves it the same way.
- Each card stops at a pull request the user can read and review, or
  at a question for the user. The user reviews each pull request
  before it merges.
- Each run has a tier, T1, T2 or T3, that the user approves with the
  run. The front hub proposes the highest tier that any card in the
  run looks to have, by pr-loop.md's Review tiers, and the user may
  pick another.
- In any run, only a plan that changes the front hub's `rules.md`
  waits for the user's plan review before build. That file is the
  user's rules file in the front hub's run folder, which no pull
  request shows. Approving the run does not approve that plan. The
  front hub alone changes that file, with `hub rules add`, `change`,
  `end` and `import`, and the change lands only when the user
  approves it. The auto hub's `common.md`, the rules file for
  workers, is not in any repository, so no plan changes it and none
  waits for it.
- In a T1 run, the worker builds every other plan. Each card ends at
  an open pull request, or at a question that parks it; while the
  user is away, its request waits in `requests.sh`. In a T2 or T3
  run, a plan that changes what the user sees daily, or adds a name
  the user types or reads, also stops. That stop is a question to
  the hub, which puts it on the card for the user with `hub ask`. It
  is not the user's plan review.
- The user reviews every other plan's pull request before it merges.
- Cards in the run may go past herdr-hub's limits on cards in
  `active` and `in-review`, since the user's approval of the run is
  the user's say-so that herdr-hub's Cards asks for before `--user`.
- The run ends when every card on the list has stopped.
- Nothing merges without the user's explicit yes.

## Before the run (front hub)

1. Make the run's folder with
   `mktemp -d ~/.local/state/herdr-hub.XXXXXX`, and note it in your
   `notes.md`. N is one more than the last auto run your notes or an
   `approved.md` in `~/.local/state/herdr-hub.*/` name; ask the user
   when unsure.
2. Pick the cards and roadmaps. Write the cards in the `todo` stage
   to `todo.md` and print them:

       hub auto todo --run "<run folder>"

   A roadmap the user wants built runs as a todo card that links its
   design and its roadmap page. Read both. When either is not
   approved, the card goes under `## Left out` with that reason.
3. Sort every todo card into one of three groups yourself, even
   when there is only one card: other-pc (the work runs on the other PC
   or uses its data), hands (it needs the user at a device, a login,
   a purchase or a choice before work can start) or alone (the rest).
   Read each card before you sort it.
4. Write `<run folder>/run.md`. Put under `## Run` the `alone` cards
   you pick, and every other todo card under `## Needs your hands`,
   `## Other PC` or `## Left out`, with a reason. Each line is the key,
   the project and the problem it solves, in plain words. Under the
   title, before the first `## ` heading, write the run tier you
   propose as a `Run tier:` line. Propose T1 when every card under
   `## Run` looks T1 by pr-loop.md's Review tiers. Otherwise propose
   the highest tier a card looks to have.

       # Auto run 2

       Run tier: T1

       ## Run
       - DEMO-007 demo: failed uploads retry by themselves

       ## Needs your hands
       - DEMO-009 demo: the new disk needs plugging in

5. Check the list until it exits 0:

       hub auto check --run "<run folder>"

   It exits 3, with one problem per line, when the list fails its
   check.
   A card the user picks may be todo, active or in-review. A card the
   user wants that is still a draft stays out of `run.md`, since the
   check refuses a draft. You may release it to todo as `herdr-hub`'s
   Cards section says. After a release, do steps 2 to 5 again, so the
   card is listed, sorted, written to `run.md` and checked. When you do
   not release it, name it and say why in the Left out line of the
   briefing you send in step 6.
6. Find out each of the user's rules that ends at a set time, such as
   a model limit until a quota resets. Ask the user when you do not
   know. When the user says they are away, save it with `hub away`,
   as herdr-hub's [away.md](../herdr-hub/references/away.md) says.
   Never write that they are away, or when they will be back, in a
   file or with `hub note`. Then send this briefing, by
   `status-updates`, and go on to step 7 in the same turn:

       Auto run 2: 3 cards run without you.
       1. demo, DEMO-007: failed uploads retry by themselves.
       2. demo, DEMO-011: the rest of the sync roadmap, 4 pull
          requests in one stack.
       ...
       Left out: DEMO-009 (demo), the new disk needs your hands.
       Rules that end: planners use Opus until 02:00.
       Each card stops at a pull request or a question for you.
       Run tier: T1. Only a plan that changes your rules.md
       waits for your plan review; every other card ends at a pull
       request for your review, or at a question for you.
       Pull requests: while you are away, workers queue each
       request. Tell me when you go away and when you are back. When
       you are back, the auto hub files them. Approve each request
       in Herdr or Moshi, where each names the pull request it
       opens. While you are here, each request comes to you at
       once. A request expires four hours after it is filed, and the
       auto hub files it again.
       Merges wait for your yes after you review.
       Watch: say "status update" at any time. The end brief comes
       when every card has stopped.
       Approve the run in Herdr or Moshi. The run's approval
       request there lists these cards and the tier. To change the
       list or the tier, tell me.

   For a T2 or T3 run, also say that a plan that changes what the
   user sees daily, or adds a name the user types or reads, stops as
   a question for the user on its card. That is not a plan
   review. The user reviews each other pull request before it
   merges, as pr-loop.md's Plans that wait says.

7. Right after the briefing, ask the user to approve the run:

       hub auto approve --run "<run folder>"

   `<run folder>` is the auto run's folder. The command files the
   run's approval request, which shows the run's number, tier and
   cards. The user answers it in the Herdr popup, in Moshi, or in a
   terminal with `pde-pr-approve`. Only the user's yes writes
   `approved.md`. Never write that file or answer the request, as
   `ai/AGENTS.md` says of every approval request.

   On exit 0 the user said yes, so start the run as "Start the run"
   says. Any other exit writes no `approved.md`, so start nothing and
   act as [references/approval-wait.md](references/approval-wait.md)
   says. After exit 3, no answer yet, end your turn with no further
   chat message. When the user answers the briefing in chat, such as
   "go", run the command again to read the request's answer.

## Start the run (front hub)

Once `approved.md` exists, check `herdr workspace list`. A workspace
labeled `auto run <N>` means the run has started, so start nothing.
Otherwise start the auto hub, agent `auto-hub-<N>`, by `herdr-handoff`,
in its own workspace labeled `auto run <N>`, on the model of the last
live `--model '...'` rule that `hub rules --run "<your run folder>"`
prints. Skip `hub launch`, since the auto hub owes only its end brief
and must get no report prods. Its handoff says only: load `auto-run` and
`herdr-hub`; you are the auto hub of run N; the run folder; the front
hub's name and run folder; each rule that ends at a set time, with its
end time; your live `--model` rule and any live `--regent-model` rule;
and any other rule the user gave for this run, each in the user's
exact words.

## During the run (front hub)

When the user says "status update", run this and print its output
word for word, then your own news:

    hub auto now --run "<auto run folder>"

When the user answers a question or a pick on one of the run's cards,
before or after the end brief, record it as `herdr-hub`'s Questions for
the user says, and send the answer to the auto hub with `hub send` in
place of the card's worker. When a pull request that changes a skill
merges during the run, send the auto hub its name the same way, since
running sessions keep the old text. When the user says they go away or
are back, save it with `hub away` or `hub back`, as herdr-hub's away.md
says. When they are back, send the auto hub that the user is back.

When the user gives a rule for this run, add it with `hub rules add`
in the user's exact words, as herdr-hub's hub-rules.md says. Send the
same words to the auto hub with `hub send`. It passes them on as
its step 9 says.

The auto hub writes to your run folder only its end brief, as
`report-auto-hub-<N>.md`, a note that it filed the queued requests
again, or a blocker that stops the whole run. Pass that note on as a
request to approve each popup, never as a command to run, as
`herdr-hub`'s Waiting on the user says.

## After the end brief (front hub)

Send the auto hub, with `hub send`, each piece of news about the
run's pull requests: a merge, a declined request, an answered comment
review, the user's answer to a parked question, and the feedback
below. The auto hub acts on it as its step 10 says.

When the user gives feedback on one of the run's pull requests,
quote the user's words in `<auto run folder>/feedback.md`, with the
pull request they are about, never a list you wrote. Feedback that
sets a rule for the rest of the run is a rule, as During the run
says. Have a fresh agent review every other open pull request of the
run against those words, by `review-plan`, and send what it finds to
the auto hub with `hub send`.

The auto hub never starts a newer hub, so nothing closes it unless
you adopt it. Each time you send it news of a merge or close, check
the run: when each of its pull requests has merged or closed and no
parked question waits, run
`hub adopt --run "<front hub's run folder>" auto-hub-<N>` in your
own pane. Otherwise wait for the next such news. The `herdr-hub`
skill says what adopting does. `hub adopt` exits 3 until the auto
hub has sent its end brief; wait for that brief, then run it again.

## The auto hub

1. Run `hub auto now --run "<run folder>"`. When it exits 3, the run
   is not approved: write that to the front hub with
   `hub report --run "<front hub's run folder>" <file>`, start
   nothing, and end your turn. Write every report to the front hub
   this way.
2. Check with `command -v` that `hub`, `card`, `herdr`, `wt`,
   `planner`, `pde-gh-write`, `pde-check`, `glimmer`, `nobs`, `jq`,
   `rg` and `python3` are on `PATH`; never run `pde-gh-write pr` to
   test it, since any `pr` command files a request. Check each model
   the workers will use, as `model-routing` says. When a tool is
   missing or no strongest model answers for the planners and
   workers, write a blocker to the front hub and end your turn.
3. Make the run's rules files. Write each of the files below only
   when it does not exist yet, as in `[ -e <file> ] || ...`, so a
   restart keeps them.

   `common.md`: copy
   [references/worker-limits.md](references/worker-limits.md) to
   `<run folder>/common.md`, and fill in each `<...>`: your name, the
   run folder, the run tier from `approved.md`, each rule that ends at
   a set time as one line ending in `until <YYYY-MM-DD HH:MM>`, each
   other rule the user gave for this run, and the models that
   answered. It is the workers' one rules file. Every handoff points
   to it and copies none of its rules. Steps 7 and 9 later change
   single lines of it. Write no line on whether the user is away:
   each session reads that on the first line of `hub status`, as
   common.md's The run says.

   A rule reaches `common.md` only when the user gave it for this run,
   in your handoff or from the front hub, and only in the user's exact
   words, as `herdr-hub`'s hub-rules.md says, since a rule in your own
   words can change what it means. Never copy a rule from your notes, a
   skill or an `AGENTS.md` file into it: each worker loads its skills
   and reads `ai/AGENTS.md` itself, and a copy goes stale. A list of
   topics, such as things to check, is not a rule, so none of it goes
   in. When a rule of the user's that no skill holds should reach the
   workers, and the user did not give it for this run, add no line for
   it. Name it in the end brief instead, so the front hub offers the
   user a fix to the skill that should hold it, by `skill-fix`, as
   `herdr-hub`'s Rules says.

   `rules.md`, your own rules: add them only with `hub rules add`,
   `change` and `end`, as `herdr-hub`'s hub-rules.md says, one command
   per rule. Never write `rules.md` yourself. Add each rule your
   handoff or the front hub gives for this run, in the same words,
   with its end tag. Tag a rule that ends at a set time with the day
   it ends, such as `(until: 2026-12-19)`, since end tags take no time
   of day. Add each model rule with `(until: never)`, so `hub handoff`
   and `hub next` find your model. Follow a rule only once
   `hub rules --run "<run folder>"` prints it as live, which means
   the user approved it. When an add exits 3 or 4, the user has not
   approved it, so the run lacks a rule the user gave for it: write
   that to the front hub as a blocker, start nothing, and end your
   turn. When the front hub writes back, run the adds again. Never
   import rules into this folder, since the run gets only the rules
   the user gave for it.

   When a rule with a set end time ends, stop following it yourself,
   and add `(ended)` to its `until` line in `common.md`, the copy the
   workers read. Its `(until: <day>)` tag ends it in `rules.md`.

   The two files every worker appends to: an empty
   `<run folder>/requests.log`, and `<run folder>/requests.sh` with
   the line `# The auto hub runs this when the user is back.`

   After a restart, run `hub rules add` again only for a rule that has
   not ended and is missing from the live rules `hub rules` prints.
   Then do step 4 only for each card not yet active, do step 5 again,
   since it writes nothing, and go to step 6's `hub status` check.
4. Move each card under `## Run` to active with
   `card move <key> active --user --why "auto run <N>, approved
   <time in approved.md>"`. Skip a card that `card show <key>`
   reports as active. Run one `card` call per shell call. Each
   call writes to the vault on the network drive and can be slow.
   When a call times out, only that card's move is in doubt.
5. Work out the stacks. Compare the files each card will change, from
   its card and the code; for a roadmap item, from its roadmap page.
   Cards that share a file run one after another: start the later
   worker after the earlier one pushes, and have it stack its branch
   on the earlier branch with `--base`. The later worker files its
   request only after the earlier pull request opens, and learns
   that from GitHub with build.md's Wait for a parent to open. When
   an unmerged branch changes a card's files, the card stacks on
   that branch; a roadmap item's branch is one example. Name each
   stack in the end brief, since the lower pull request must open
   first. When the earlier card stops without pushing, do not start
   the later card. It counts as stopped, and the end brief lists it
   as waiting on the earlier one. A roadmap item's worker works out
   the stacks within its roadmap itself.
6. Start one worker per card with `hub launch`, as `herdr-hub`'s The
   sessions says, with its handoff file as the second argument, as agent
   `<key in lower case>-auto`, in its own workspace named as
   `herdr-hub`'s Sidebar names say. Each worker directs other agents, so
   it is an orchestrator. Start it on the model and reasoning level that
   `model-routing` gives an orchestrator. `hub auto now` reads its
   status file by the agent name. Its handoff says only: load
   `auto-run`; you are the worker of the card; read common.md first and
   follow pr-loop.md; the card; the branch it stacks on; and for a
   roadmap item, its design and roadmap page. After a restart, check
   `hub status` first and start no second worker for a card.
7. Watch the run. Start `hub next` as `herdr-hub`'s Wake on news
   says, with `--timeout` set to the seconds until the nearest of
   these times:
   - an `until` time in common.md that has not ended
   - four hours after the newest line for a PR folder in
     `<run folder>/requests.log`, when its pull request is not open
   - 30 minutes after a running worker's status file last changed

   On each wake, check all three. When a rule's time has passed, tell
   each running worker with `hub send` that the rule ended, and add
   `(ended)` to its line in common.md. When a request has expired,
   read `request.result` in its PR folder, the worker's folder for
   that pull request. The request's line in `requests.log` names that
   folder. ship.sh
   writes that line only when it files a new request. When
   `request.result` starts with `exit 3`, the request was still
   waiting, so add its ship.sh line to `<run folder>/requests.sh`
   with pr-loop.md's Ship snippet, which adds no second copy. A line
   stays in `requests.sh` after its request is approved, and
   rerunning the file is safe, since ship.sh skips approved and
   declined requests. So when the front hub says the user is back,
   and each time a request expires while the first line of
   `hub status` says `user here`, run
   `bash <run folder>/requests.sh` yourself. Then write the front hub
   a note that the requests are filed, so the user only approves each
   popup. Never ask anyone to have the user run it, since running it
   wastes the user's time on a step you can do. You alone
   queue an expired request again; a worker adds a waiting parent's
   line only to keep it before its child's, as Ship says. Add no line
   for any other result:
   ship.sh files nothing after a decline or an interruption, and the
   end brief lists the request. When a worker's status file is more
   than 30 minutes old, check its session with `hub status`; when it
   stopped without a report, ask it with `hub send` for its report.
8. Handle reports as `herdr-hub` says, except: never message the
   user. Each question that pr-loop.md's Plans that wait sends to
   the user, and each blocking question you cannot answer, goes on
   its card with `hub ask`, as `herdr-hub`'s Questions for the user
   says. Answer every other question from the user's rules;
   when none applies, take the simplest choice and have the worker
   record what it loses as a known limit in the plan's notes.
   - A plan that changes the front hub's `rules.md` goes on its card
     with `hub ask --wait rule` in any run, so it waits even while the
     user is away. The worker adds the plan to `/artifacts` and names
     its title (or its path when `hub artifacts` is unavailable), as
     `status-updates` and `pr-loop.md` say. The user reads the plan
     and answers through the front hub; only a yes lets it build.
   - The worker parks the pull request of each such question: it
     stops that pull request and its children until the answer
     comes, and keeps building other stacks. When the front hub
     passes the user's answer, send it to the worker with `hub send`
     while it runs. Otherwise start a session that resumes from the
     PR folder's `status.txt` with `hub launch`, as in step 6.
   - While the user is away, most questions become picks, as
     herdr-hub's [away.md](../herdr-hub/references/away.md) says.
     Send the worker each pick's choice at once, from your own
     `hub ask` or passed on by the front hub, saying it is a pick, so
     it builds on that choice instead of waiting. Later send the
     user's answer to it.
   - In a T1 run, the worker asks no question that Plans that wait
     would stop a T2 or T3 run for. It takes its recommendation and
     records it, as Plans that wait says. That choice is not a pick.
9. After each report, run `hub auto now --run "<run folder>"` so
   `brief-now.md` stays current. When the front hub says a skill
   changed, tell each running worker to load it again. When the
   front hub sends a rule the user gave for this run, add it with
   `hub rules add` in the user's exact words, as the rules-file step
   says. Only once that command exits 0, add the line under The run
   in `common.md` and send each running worker the same words with
   `hub send`. On exit 3, let running workers continue and rerun the
   same add on a later wake; on exit 4, drop it. When finding
   why something failed takes more than two commands, hand the search
   to a subagent and read only its report.
10. When every card has stopped, write the end brief by
    `status-updates` and send it to the front hub with
    `hub report`, as step 1 says. It holds, from the
    workers' last reports:
    - per card: its project, the problem it solves, the result,
      whether a comment review waits, and the checks run and not run
    - a table of the pull requests: what each does, its tier and its
      changed lines, and a link to each summary a worker wrote
    - each choice a worker made in place of a question in a T1 run,
      for the user to decide at the pull request review
    - the stacks, such as "A, B, C" and "A, D", each pull request on
      the one before
    - the worst bugs the reviews caught
    - each request's state (open, waiting, queued, held, declined,
      interrupted or parked) and when it expires
    - when `requests.sh` holds a request, that you file its requests
      once the user is back, as step 7 says; each request waits up to
      about 90 seconds for the user's answer
    - what the user must do, in order: approve each request once it
      is filed, merge the parents of held pull requests,
      answer blocking questions, then do the comment reviews
    - for each held pull request, what to do after its parent
      merges, and that you start a new session for it when the front
      hub says the parent merged
    - the output of `hub brief --run "<run folder>"`
    - what went wrong in the run, the workers' own slips, and work
      left for later
    - each rule of the user's that step 3 left out of `common.md`, for
      the front hub to offer as a skill fix

    Then end your turn, but stay the run's hub. When the front hub
    sends news after the end brief, start a session with `hub launch`,
    as in step 6, for each pull request it touches, as pr-loop.md's
    After a pull request opens says: a fix for feedback, a held pull
    request whose parent merged, a child's comment review once its
    parent's is answered, parking the children of a declined request,
    or an answer to a parked question, as step 8 says. A session for
    a held pull request follows its item's page, where pr-loop.md's
    Your last report puts the steps.

## References

- [references/worker-limits.md](references/worker-limits.md): read
  as the auto hub at step 3, which copies it to `common.md`, the
  run's rules file.
- [references/pr-loop.md](references/pr-loop.md): read as a worker,
  for each pull request's loop, review tiers, the privacy review
  before each push and the plans that wait for the user's plan review.
  A session that resumes a held pull request reads it first: its Your
  last report gives the steps after the parent merges, with a privacy
  review before the push and another before ship.sh.
- [references/build.md](references/build.md): read as a worker, for
  the commands each step of the loop runs.
- [references/prompts.md](references/prompts.md): read as a worker,
  for the briefs of planners and reviewers.
- [references/pitfalls.md](references/pitfalls.md): read as a worker
  when something goes wrong.
- [references/approval-wait.md](references/approval-wait.md): read as
  the front hub when `hub auto approve` exits non-zero, on a yes in
  chat, or a changed list or tier.
- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above,
except that pr-loop.md's Never list still holds, and so does the first
rule of `herdr-hub`'s Rules, on approvals and questions shown in
another session's pane. Here
"the user" is the human who asked for the run, not a parent agent.
When the user corrects how you brief, start, plan, build, review,
ship or report an auto run, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name `auto-run`, and
offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
