---
name: card-writing
description: Writes and reviews the kanban cards that the `card`
  command keeps as notes in the user's Obsidian vault. It searches
  the open cards first, keeps the user's words as given, marks its
  own wording, and proposes acceptance criteria only when the user
  gave none. It keeps Context to a short problem statement and puts
  detail for agents in the Appendix. It shows the whole proposed card
  before `card new` runs. For a research request, the agent instead
  makes the card with `card research`, starts the research at once
  and asks the user nothing. Use when a session needs a card written,
  or a card's title, Context or criteria reviewed, and when the user
  asks for research. Not for stages, releases or board limits, which
  the `herdr-hub` skill owns, or for doing the research itself, which
  skills such as `research-codebase` own.
metadata:
  scope: personal
---

# Card Writing

A card is one piece of work on the user's kanban board. This skill
owns its title and sections, and how a proposed card reaches the
user. `card new` makes the card in the `draft` stage; the Cards
section of the `herdr-hub` skill owns that stage, releases and the
board's limits. The hub also makes cards itself, and those follow
`herdr-hub`: its question cards hold a question for the user, and
its adopted cards cover work already running.

## Inputs

- Words the user dictates for the title, Context and criteria. The
  user may instead ask for a proposed card and give no words.
- The project, which `card new` calls PROJECT: the project folder's
  name, such as `DevEnv`, the same name `card list --project` takes.
  Ask which project the card belongs to when the user names none.
  A research card needs no question: see "Research cards".
- The kind: `build` ends in a change to code, config or the running
  setup; `research` ends in a document or a decision. Ask which
  kind the user wants when the work fits both. A research request
  needs no question: see "Research cards".
- The `card` command. `card --help` lists the subcommands, and
  `card new --help` shows the file layout `--from FILE` takes.

## Research cards

A research card is a record only: the user asks for research, not for
a card, and never reads it. So it gets no review, no approval and no
question, and the research starts in the same turn as the request.
For a research card, the sections "Search existing cards", "Review
the draft before the user sees it", "Show the proposed card and get
approval" and "Make the card" do not apply.

1. Run `mktemp -d ~/.local/state/pde-card.XXXXXX` and write a file
   there in the `--from FILE` layout. Put the user's request, word
   for word, as its Context, in lines that start with `- `. Give it
   a short title of your own, and one `- [ ]` criterion that names
   the research note, the note in the vault that will hold the
   findings. This criterion is the one an agent sets, since the card
   skips the release at which the user sets criteria.
2. Use the project of the repository you work in, else the one the
   request is about.
3. Run `card research PROJECT --from FILE --by <your agent name>`,
   with the agent name "Make the card" step 3 describes. When
   `HERDR_PANE_ID` is set, add `--session` so the card records this
   session. `card` makes the card in the `active` stage and prints its
   key. It fixes a title that breaks one of its title rules instead of
   refusing it.
4. Start the research.

- Never ask the user about a research card: not its title, project,
  kind, text or criteria. Never ask about the research either, such
  as its scope. When the research could go more than one way, pick
  the likeliest reading, say which in the research note, and go on.
- Sending the findings, and waiting for the user to read them before
  the card is done, is not a question about the card.
- When `card research` refuses, such as for a project with no
  `Project code:` line, make no card and start the research anyway.
  Say in the findings message that no card was made, and why.
- Name the card to the user only by its key, in the message that
  brings the findings.

## Search existing cards

Before you write a proposed card, search the work's key words and
list the open cards, those not in `done` or `dropped`. Search even
when told to create nothing: an unsearched card can repeat one.

```bash
card grep PATTERN --project PROJECT
card list --project PROJECT --tabs
```

- `card list --tabs` prints key, stage, kind, project and title per
  line, so column 2 is the stage. Pipe it through `awk -F'\t'
  '$2 != "done" && $2 != "dropped"'` for open cards only.
- `card grep` prints `KEY Section: line` and no stage, so read each
  matched key's stage in the unfiltered `card list --tabs` lines.
- When an open card may already cover the work, report it under
  "Not part of the card" and ask whether to use it instead.
  Dictated words never go there; "Keep the user's words" says why.

## Write the proposed card

The user reads a card on a phone, so the title, Context and criteria
stay short. Detail that only an agent needs goes in the Appendix.

- The title names the outcome in 4 to 8 words and reads like a
  commit title, often starting with a verb. `card` owns the other
  title rules: `card new` refuses a title that breaks them and prints
  why. When that happens after the user approved the card, show the
  refusal and a new title, and get approval again.
- Context opens with the problem, stated as a known fact, such as
  "Uploads that fail on a slow link never run again."
- Start each Context line with `- `, as `card new --help` shows,
  since the hub reads only such lines.
- Context you write has at most three lines.
- Add a line on what the work gains only when the problem does not
  show what it costs the user, such as time or lost work.
- Write no framing sentence, such as "This card proposes ...": the
  problem itself tells the user why the card matters.
- Each Context line makes one claim. Split a line that packs the
  problem, its cause and its cost, as `plain-direct-english` says.
- Never justify a card by citing another card, a plan or who chose
  it: the reader needs the reason itself.
- The user sets the acceptance criteria, as `herdr-hub` says. Propose
  one to three short, checkable ones only when the user gave none,
  and mark each one as your wording, like a title you wrote. A
  research card is the exception, as "Research cards" says.
- A card has at most three criteria, the user's own included. When
  the user dictates more, keep them all and ask below the card which
  to drop or move to another card. More criteria make a card too big
  for one piece of work.
- Each criterion is one line the card's own work finishes alone: a
  `build` card's names a result in use, a `research` card's the
  document or decision it ends in.
- A criterion whose result is used through an existing public
  command, flag, config key or API names it exactly, such as
  `card move --user`. The user and other programs depend on that
  name. Leave new designs and internal mechanisms to plans.
- No criterion asks for docs, such as a README: docs come with the
  work. A card whose whole result is a how-to doc is the exception.
- The title and criteria name no repository, file, function or other
  code detail, and use no jargon. Put such detail in the Appendix. The
  public names in the rule above are the exception.
- A card about work shared between harnesses, the programs that run
  an agent, says nothing about harnesses anywhere in the card, the
  Appendix included, not even "any harness" or "every harness": a
  name ties the work to one, and any mention drags harnesses into
  the card.
  Name none below the card either, not even to say you left them
  out, since the user already knows which ones they run.
- Use the names the project already uses: a term its reader has not
  met looks like new work, and they stop to ask what it means.
- A card that lists steps of its own numbers them 1 to N in the
  work's order, with no phases or letters: one numbering lets a
  reader match one step across the card.
- The Appendix holds what an agent needs and the user may skip, one
  item per line: the reason for a criterion when Context does not
  show it, the meaning of a term a new reader may not know, and each
  fact you checked, with its source. An agent who cannot see why a
  criterion matters cannot tell whether it is done or safe to drop.
- Each Appendix item sits under a heading `### Agent Notes on`
  followed by the name of the card section it explains, as the
  Output format shows: a criterion's reason under `### Agent Notes on
  Acceptance Criteria`, a fact about the problem under `### Agent
  Notes on Context`. `card outline` lists each such part, so an
  agent reads only the one it needs. `card new` refuses Appendix text
  outside such a part.
- The Appendix adds no work: the criteria alone say when the card is
  done.
- The Appendix is part of the card and holds facts about the work
  only. A remark about the card itself, such as an open card that
  may cover the same work or which lines you wrote, goes under "Not
  part of the card".
- Leave the `## Notes` section out of the file for `card new`; the
  Agent Notes parts belong to the Appendix. Notes is the user's own
  text, so `card new` refuses it.

## Keep the user's words

- Keep words the user dictated as given. While drafting you may fix
  speech-to-text errors, case, punctuation and fillers. These fixes
  stay the user's words, so they get no "(my wording)" mark. Before
  any yes, fixes are just draft text.
- Never shorten a dictated title. Everything the user dictates after a
  field name, such as "Context:", stays there until the next field
  name, even a sentence that reads like a request, a reminder or
  another topic. Never move it to the Appendix or to "Not part of
  the card": the user dictated it for that field, so moving it out
  changes what the user asked for. Ask below the card instead.
- Words the user dictates for Notes stay theirs to add, since `card
  new` refuses Notes. Quote them in a question below the card, which
  says the user adds them to the card's file in the vault after
  `card new` runs.
- After the user's yes, a plain fix such as a capital first letter
  or no final period needs no new approval; any other change does.
- Wrong user text means a fact or name you can show is wrong, such
  as a file name that does not exist. Propose changing only the
  wrong words. Show the old text and the new text below the card.
  Change the card only after the user says yes to that change.
- `hub groom` starts the groomer, a model session that suggests
  refinements, which change drafts. The groomer treats every draft line
  as the user's, since a card file marks no agent line. The user's
  words win over the other rules here, so a refinement only fixes wrong
  facts, grammar and spelling, and adds criteria to a draft with none.
  The user's yes to a refinement is the yes those fixes need.
- A title or any section line you wrote is your wording.
  Write "(my wording)" after it in the review message, never in the
  file for `card new`, since `card` copies section text as written.

## Review the draft before the user sees it

Two fresh reviewers check each proposed card before you first show
it to the user. A review the user has to ask for costs them a round,
and so does each wrong fact or unexplained term they find
themselves. This section covers proposed cards only; "Review an
existing card" needs no reviewers.

When you ask the user to make a card another session drafted, such
as a draft a planner reported to the hub, you run these reviews
first, since that session started none.

1. Try to answer each Open Question, and each question you would ask
   below the card, from the code, docs and CI it is about. Move each
   answer into the card, as a checked fact in the Appendix or as a
   change to Context or a criterion, and drop the question. A
   question that stays open says why in its own text, such as "the
   docs do not say which version CI tests". A reviewer who finds the
   answer in a minute has wasted a turn.
2. Run the sentence checker of `plain-direct-english` on the file
   for `card new`, and fix each line it prints, so no reviewer spends
   a turn on filler:

   ```sh
   python3 ~/.agents/skills/plain-direct-english/scripts/check_sentences.py <card file>
   ```

3. Start two fresh agents. Neither one wrote the draft, since an
   author reads past the gaps in their own text. Pick the facts
   reviewer's model as a `card-facts-review` job, and the new-reader
   reviewer's as a `card-reader-review` job. `<start>` names the tool
   you start them with; "Pick the model" in `model-routing` lists the
   values, and says how to start each agent with the printed model:

   ```sh
   python3 ~/.agents/skills/model-routing/scripts/pde_route.py card-facts-review --start <start>
   python3 ~/.agents/skills/model-routing/scripts/pde_route.py card-reader-review --start <start>
   ```

   Brief each one to find faults, not to approve the card, since a
   reviewer asked to approve tends to approve. Neither one edits a
   file or starts an agent. Each one reports its findings, marks
   each one required or optional, and names the line it is about:
   - The facts reviewer gets the file for `card new`, the path to
     this skill and the path to the project's checkout. It checks
     each claim in Context, criteria and the Appendix against the code,
     docs, CI and open cards, such as a file or command that does
     not exist. It checks the card against this skill's rules, and
     against each skill the card's work would change or follow. It
     tries to answer each question from the code, docs and CI, and
     reports each answer with its source. It also asks:
     - Usability: is the result easy for the user to use, with few
       steps they run by hand?
     - UI/UX: when the work changes a screen, a message or a command
       the user sees, do the criteria say how it should look and
       behave?
     - Development: could a worker build the card from its text, and
       which gap, risk or missing criterion would stop the work?
   - The new-reader reviewer gets only the title, Context, criteria
     and Open Questions of the file for `card new`, not the
     Appendix. The user may skip the Appendix, so these parts must
     make sense without it.
     It loads `plain-direct-english`. It reports each term it does
     not know, each line with more than one claim, each criterion
     that does not follow from the problem in Context, and each
     question that does not say why it is open.

   A wrong fact, a broken rule of this skill or of a skill the work
   follows, a gap that would stop a worker, or a line the new reader
   cannot follow is a required finding. A usability or UI/UX finding
   is required when it names a criterion the card lacks, such as how
   a new screen fits a phone; otherwise it is optional. Two kinds of
   new reader finding are optional when the Appendix covers them,
   since an agent reads the Appendix. The new reader does not see the
   Appendix, so you check whether it covers them:
   - a name the project already uses, such as an app's name, when
     the Appendix explains it, since the user knows the name;
   - a criterion that does not follow from Context, when the
     Appendix gives its reason.
4. Fix each required finding before you show the card. Fix an
   optional finding when it is quick, and drop the rest. A finding on
   words the user dictated becomes a question below the card instead,
   since "Keep the user's words" still holds.
5. Name each review below the card, the skipped ones too, such as
   "Reviewed: facts, new reader." or "Reviewed: facts; new reader
   skipped, dictated card."

After the first show, start a fresh facts reviewer on each line you
add in your own wording, before you show the card again. Pick its
model as a `card-facts-review` job, and give it the brief in step 3.
A line the user dictated needs no new review.

Some cards skip a review:

- A hub question card or adopted card skips this whole section. Its
  text holds a question for the user or describes work already
  running, so it sets no new scope.
- A groomer proposal skips this whole section, since `hub` starts no
  reviewers. The user reviews each proposal before it changes a card.
- A card whose title, Context and criteria the user dictated gets
  the facts review only. The new-reader review finds only faults in
  how the card reads, and the user's words stay as given. Each facts
  finding on those words becomes a question, as step 4 says. A card
  with any line in your own wording outside the Appendix gets both
  reviews.
- When another agent gave you this task, such as a hub that asked
  you for a card draft, start no reviewers unless it asked you to.
  Say in your report that the reviews did not run, so that agent
  runs them before the user sees the card.

## Show the proposed card and get approval

- The proposed card shows the project, the kind, the title and every
  section the card file will have, Open Questions and the Appendix
  included, as the Output format shows.
- Each later message about the card shows the whole card again, so
  the user reads one current text. An answer to a question is not
  approval: put it in the card, show the whole updated card, and
  wait for a new yes. Only a yes to the text shown makes the card.
- Any change to approved text cancels that approval, except the
  plain fixes "Keep the user's words" allows.
- Ask the user each question you have about the proposed card, below
  the card, in the short form the `status-updates` skill owns. Put a
  question only the worker, the session that later does the work,
  can answer while doing it, in its Open Questions section.
- Keep the message short and readable on a phone: cut each line a
  card does not need, and keep lines short.

## Make the card

1. Wait for the user to say yes to the card text you showed.
2. Run `mktemp -d ~/.local/state/pde-card.XXXXXX` and write the
   approved text there as a file in the `--from FILE` layout, with
   `- [ ]` lines under Acceptance Criteria.
3. Run `card new PROJECT --from FILE --by <your agent name>`. `--by`
   names who acts, for the Log: your agent name, such as this
   session's Herdr agent name, else a short name for yourself.
   `--user` records in the Log that the user asked for the card.
   Pass it only when the user tells you to; a yes alone is not that.
4. `card new` prints the new card's file name, whose first word is
   its key. Read the card back with `card show KEY`, and check it
   against the approved text. When it differs, show the user the
   difference, and after they say yes fix it with the commands in
   "Review an existing card" (title with `card set`), or for the
   Appendix as that section says.

When `card new` refuses the project because its folder has no
`Project code:` line, follow the Cards section of the `herdr-hub`
skill: that skill owns proposing and writing the line.

## Review an existing card

- Read the card with `card show KEY`, then apply the rules in
  "Write the proposed card" and "Keep the user's words" to it.
- Report each finding with the full text you propose, so the user
  reads the result, not a description of it.
- Change the card only after the user says yes to that text. `card
  edit KEY SECTION N "<text>" --by <your agent name>` replaces item N,
  and with `--remove` it removes item N; `card add KEY SECTION "<text>"`
  adds one; `card set KEY title "<text>"` changes the title and takes
  no `--by`. SECTION is one of Context, `Acceptance Criteria`, `Open
  Questions` and Decisions, quoted when it has a space, and N is the
  item's number in `card show KEY --section SECTION`, counting from 1.
- These commands cannot change the Appendix. For an Appendix
  finding, show the user the Appendix text you propose, and the user
  edits the card's file in the vault by hand.

## Output format

The file for `card new PROJECT --from FILE`. The project is the
command argument, so the file holds the kind and the sections:

```text
---
title: Retry failed uploads
kind: build
---

## Context
- Uploads that fail on a slow link never run again.
- The user sends each failed upload again by hand.

## Acceptance Criteria
- [ ] A failed upload retries on its own.
- [ ] The user sees each retry in the log.

## Open Questions
- How many retries does a slow link need? No log records how often uploads fail.

## Appendix
### Agent Notes on Context
- Checked in upload.sh: the upload command has no retry.
- Checked in the upload log: it has one line per failed upload.

### Agent Notes on Acceptance Criteria
- The log criterion matters because the user reads the log to learn whether an upload still runs.
```

The review message shows that card, marks each line you wrote, and
asks its question below it:

```text
Proposed card, project DevEnv, kind build:
title: Retry failed uploads (my wording)

## Context
- Uploads that fail on a slow link never run again. (my wording)
- The user sends each failed upload again by hand. (my wording)

## Acceptance Criteria
- [ ] A failed upload retries on its own. (my wording)
- [ ] The user sees each retry in the log. (my wording)

## Open Questions
- How many retries does a slow link need? No log records how often uploads fail. (my wording)

## Appendix
### Agent Notes on Context
- Checked in upload.sh: the upload command has no retry. (my wording)
- Checked in the upload log: it has one line per failed upload. (my wording)

### Agent Notes on Acceptance Criteria
- The log criterion matters because the user reads the log to learn whether an upload still runs. (my wording)

Reviewed: facts, new reader.
Nothing is made yet; say yes and I run `card new` for this card.

Not part of the card:
- The open card DE-012 may cover the same work.

**Q1. Retry uploads (DE-012): reuse the open card or add this one?**
- A: reuse DE-012, drop this card **(rec)**
- B: keep both cards

Reply like `Q1A`.
```

## Guardrails

- Never copy a plan or research note into a card section: the reader
  needs only the card's own words; ask about such text below the card.
- Text the user dictates wins over that rule: keep dictated words
  that came from a plan, and ask about them below the proposed card.

## When a tool is missing

- When `card` is not installed, skip the search, and draft and show the
  card as usual. After the user's yes, write the approved text file from
  "Make the card" step 2 and give its path, so a later session or the
  user can run `card new --from` once `card` is installed.
- When `card` or its `research` command is missing and the user asks
  for research, make no card and start the research. Say so in the
  findings message.
- When you cannot start another agent, check the draft yourself
  against both reviewer briefs in "Review the draft before the user
  sees it". Write below the card "Reviewed: none; no agent could
  start." in place of the usual line.

## Final checks

For a research card, only the last line applies.

- You ran `card grep`, and `card list --project PROJECT --tabs`,
  before writing the card, unless `card` is not installed.
- Dictated words are kept as given, each in the field it was dictated
  for. Your lines are marked "(my wording)" in the message only.
- Context opens with the problem, has at most three lines you
  wrote, and holds no framing sentence. Each line starts with `- `
  and makes one claim.
- The card has at most three criteria. They are the user's, or
  yours and marked as yours. None asks for docs, and each names the
  card's own result.
- Reasons, term meanings and checked facts sit in the Appendix's
  `### Agent Notes on SECTION` parts, not in Context, the criteria
  or Notes. The Appendix holds no remark about the card and no words
  dictated for another field.
- A card about work shared between harnesses names none, in the
  card or below it.
- Before the user saw the card, you and the facts reviewer tried to
  answer each question from code, docs and CI.
- Each review this card needs ran before the user saw it, and the
  message names each review, the skipped ones too.
- Every message about the card shows the whole card, also after a
  review or a worker's answer changed it. Remarks about the card go
  under "Not part of the card", and its questions take the
  `status-updates` form.
- The user approved the exact text shown before `card new` ran.
- A research card was made with `card research` from the user's
  request word for word, the research started in the same turn, and
  the user saw no question about the card or the research.

## References

- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above.
When the user corrects how you write, review or make a card, follow
[skill-fix](../skill-fix/SKILL.md) with the skill name
`card-writing`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
