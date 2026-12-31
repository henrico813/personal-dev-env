# A hub and the gate

Read this before you start a card's worker, before you move a card
to `in-review`, when a review session reports, when a worker
reports finished work on a card in a project with a gate, and before
you act on a card stalled with `correction limit reached`. A review
session is named `<key in lower case>-review-<n>`, with n its session
number.

`hub gate` lets a card into in-review only when its project's checks
passed and another session approved a review, both on the files its
pull request carries. A project has a gate once the user gave it a
check profile, its list of check commands. To see whether a card's
project has one, run `hub gate check --run "<run folder>" <KEY>`.
With none it prints only `<KEY> no gate: no check profile`.

- With no check profile, nothing on this page changes a move: move
  the card with `card move`, as SKILL.md's Cards says.
- With one, a card whose worker built code moves only through the
  gate, and its worker runs the gate's steps, as in an auto run.
  There, pr-loop.md sends the worker to them. Outside an auto run,
  run `hub gate check --run "<run folder>" <KEY>` before you start
  the card's worker. With a gate, add the page to the card's
  Decisions before `hub start`, as start-workers.md's A todo card
  says, since the handoff it writes copies that section and the
  worker then reads the page before its first code review:

      card add <KEY> Decisions "gate: read ~/.agents/skills/auto-run/references/gate.md"

  Name the page in a handoff you write for `hub launch`. When the
  worker already runs, send it the page's path with `hub send`.

  By that page the worker runs the checks with `hub gate verify`,
  starts a review session with `hub launch`, and moves the card with
  `hub gate promote <KEY> --review`.
- A review session, which auto-run's gate.md defines, reports for
  the card's worker. Read its report with `hub read`, as Wake on news
  says, and send nothing for it. The rename hides nothing from the
  worker, since it reads the session's own copy and result file, and
  `hub gate review` reads the review that `hub report` saved.
- The worker moves a gated card and adds its `next:` note itself.
  Its report of finished work says its promote printed
  `<KEY> moved to in-review`. Only then add the pull request to the
  review list, as Merges says. Before that line the card is still
  active, and its pull request is not ready for the user.
- A refused gate command is the worker's to fix, as auto-run's
  gate.md's When a command refuses says. Never follow a refusal with
  `card move`.
- `hub gate promote --why TEXT` runs `card move --user --why TEXT`,
  so the move counts as the user's and passes a full in-review stage.
  So a worker passes it only on the user's word, as the item on the
  two limits in SKILL.md's Cards says for `--user`. An auto run's
  worker passes it with the reason line of its card's move to
  active, since the user approved that run's cards, as auto-run's
  gate.md's Promote says. Any other worker passes none: at a full
  stage promote refuses with `card`'s message, and the card stays
  active.
- `card move` stays for a card the gate has nothing to check. Move
  it as SKILL.md's Cards says. These cards are:
  - a card that waits, before any build, on a plan or a question for
    the user, since the gate has no built files to read;
  - a research card, which goes to `done` as Merges says, for the
    same reason;
  - a card whose pull request merged, since the user already
    reviewed its code;
  - a card back from `blocked`. It goes to in-review only when the
    outside reviewers approved or asked the user a question, so it
    carries the code the user reviewed before it went there, as
    [blocked.md](blocked.md) says. When they asked for changes, it
    goes to active, and its fix goes through the gate again.
- `card move` is never gated, so the user can always move a card by
  hand. Never use it for a gated card with built code unless the
  user tells you to for that card.
- Never pass `--override-reason` to `hub gate promote`, and never
  run `hub gate reset`. Both are the user's alone, since each lets
  code past a check or a review. Give the user the command instead.
- `correction limit reached`: the gate ended the card's fix loop, as
  auto-run's gate.md's The correction limit says, and `hub waiting`
  shows the active card as stalled. The open findings are in the
  worker's `blocked` report and in the newest review session's
  report in the run folder, `report-<key in lower case>-review-<n>`
  with `.<HHMM>.read` once you read it. Start no session to fix
  them, and send the worker no fix. Ask the user on the card with
  `hub ask --wait approval`, so the question waits even while the
  user is away and never becomes a pick, as [away.md](away.md) says,
  since only the user lets code past a review. Give the open
  findings, and `hub gate reset <KEY>` as the user's command that allows
  more correction rounds. Once the user says they ran it, tell the
  worker with `hub send` to go on, since it reaches a session that
  idles, is done or is parked, as Send to a session says. Only when its
  session is gone, start a new one with `hub launch`, from a handoff and
  model as The sessions says, and name auto-run's gate.md in it. Either
  way the worker goes on with auto-run's gate.md's The gated loop.
