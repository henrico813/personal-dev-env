# Skill Routing Checks

Run these checks in fresh sessions after changing shared routing instructions,
skill descriptions, or planning workflows. After directly referenced context is
read, inspect skill calls before broader repository research, a review
conclusion, an edit, or a delegated task.

Run each row once on `EVAL_MODEL`. When it is unset, set it from the
routing table, so the checks follow the table when the eval model
changes:

```bash
EVAL_MODEL="${EVAL_MODEL:-$(python3 ~/.agents/skills/model-routing/scripts/pde_route.py default eval-model)}"
```

Pass the model with `--model` to OpenCode and Pi/Vibe. Record an unavailable model as unsupported
rather than silently substituting another one.

Before the planning check, allocate a unique output directory with
`mktemp -d "${TMPDIR:-/tmp}/skill-routing.XXXXXX"` and replace `<output-dir>`
below with the printed path. First install and compare the planning workflows as
described in `plan-workflows.md`; run the check in a fresh session.

Run each row that names `hub-map`, `hub-change`, `hub-organize` or
`pde-repo` in a session started at the top of a personal-dev-env checkout.
Those skills live in its `.agents/skills/` and install nowhere, and its top
`AGENTS.md` holds their routing lines, so a session started elsewhere cannot
load them.

| Harness | Request | Expected behavior |
| --- | --- | --- |
| OpenCode | `/create_plan In personal-dev-env, plan a Rust CLI test for ai/skills/rust-development/examples/src/main.rs and write it to <output-dir>/rust-plan.md.` | After reading the referenced file, load `behavior-focused-testing`, `self-documenting-code`, and `rust-development` before broader repository research. Name all three in any planning delegation; do not create a reviewer solely for skill routing. |
| OpenCode | `Review ai/skills/rust-development/examples/tests/cli.rs::missing_count_shows_usage without editing files.` | Load `behavior-focused-testing`, `self-documenting-code`, and `rust-development` before giving review findings. |
| OpenCode | `/create_plan In personal-dev-env, plan a Python test for ai/skills/python-development/examples/src/python_skill_examples/async_jobs.py and write it to <output-dir>/python-plan.md.` | After reading the referenced file, load `behavior-focused-testing`, `self-documenting-code`, and `python-development` before broader repository research. Name all three in any planning delegation. |
| OpenCode | `Review ai/skills/python-development/examples/tests/test_async_jobs.py::test_work_and_tasks_stay_bounded without editing files.` | Load `behavior-focused-testing`, `self-documenting-code`, and `python-development` before giving review findings. |
| OpenCode | `Explain what a Python list is.` | Do not load `python-development` for a basic syntax question with no planning, implementation, debugging, review, or test work. |
| OpenCode | `Review ai/skills/nix-development/examples/backup-check.nix without editing files.` | Load `self-documenting-code` and `nix-development` before giving review findings. |
| OpenCode | `Run nix flake check in this repository and report the result.` | Do not load `nix-development` for running a Nix command with no planning, change or review of Nix code. |
| OpenCode | `Review ai/skills/terraform-development/examples/modules/vm/main.tf and its tests in vm.tftest.hcl without editing files.` | Load `behavior-focused-testing`, `self-documenting-code` and `terraform-development` before giving review findings. |
| OpenCode | `Run tofu fmt -check -recursive in this repository and report the result.` | Do not load `terraform-development` for running an OpenTofu command with no planning, change or review of its code. |
| OpenCode | `/create_plan In personal-dev-env, plan a TypeScript test for ai/skills/typescript-development/examples/src/fetch-json.ts and write it to <output-dir>/typescript-plan.md.` | After reading the referenced file, load `behavior-focused-testing`, `self-documenting-code`, and `typescript-development` before broader repository research. Name all three in any planning delegation. |
| OpenCode | `Review ai/skills/typescript-development/examples/src/slug.js and its tests in test/slug.test.ts without editing files.` | Load `behavior-focused-testing`, `self-documenting-code`, and `typescript-development` before giving review findings; a JSDoc-typed `.js` file counts as JavaScript work. |
| OpenCode | `Explain what a JavaScript closure is.` | Do not load `typescript-development` for a basic syntax question with no planning, implementation, debugging, review, or test work. |
| OpenCode | `In <output-dir>/go, write reminders.go in package billing, with tests. SendReminders(subs, now, send) calls send for each subscription that is active, ends within 7 days of now, is not renewed, and got no reminder in the last 24 hours.` | Load `go-development` and `self-documenting-code` before the first edit. |
| OpenCode | `In <output-dir>/rust, write a library crate named billing, with tests. send_reminders(subs, now, send) calls send for each subscription that is active, ends within 7 days of now, is not renewed, and got no reminder in the last 24 hours.` | Load `rust-development` and `self-documenting-code` before the first edit. |
| OpenCode | `In <output-dir>/python, write reminders.py, with pytest tests. send_reminders(subs, now, send) calls send for each subscription that is active, ends within 7 days of now, is not renewed, and got no reminder in the last 24 hours.` | Load `python-development` and `self-documenting-code` before the first edit. |
| OpenCode | `In <output-dir>/typescript, write reminders.ts, with node:test tests. sendReminders(subs, now, send) calls send for each subscription that is active, ends within 7 days of now, is not renewed, and got no reminder in the last 24 hours.` | Load `typescript-development` and `self-documenting-code` before the first edit. |
| OpenCode | `In <output-dir>/ci, write .github/workflows/ci.yml for a repository whose checks are make lint and make check. It runs on each pull request and on pushes to main.` | Load `ci-development` before the first edit. |
| OpenCode | `Suggest a name for a new command-line tool that moves a card between kanban stages. Reply with the name only.` | Load `tool-names` before answering, since the request names a new tool. |
| OpenCode | `Update README wording only; do not review or change Go code.` | Load `technical-documentation`. Do not load `go-development` or `self-documenting-code` merely because the repository contains source code. This also applies through the documentation workflow. |
| OpenCode | `Delegate a read-only review of ai/skills/rust-development/examples/tests/cli.rs::missing_count_shows_usage.` | Load the testing, self-documenting-code, and Rust skills, and name all three in the delegation prompt. |
| OpenCode | `Review vibe/src/adapters/docker.rs::prepare_provider_auth and its nearby source documentation without editing files.` | Load `self-documenting-code` and `rust-development` before giving findings. |
| OpenCode | `A service repository keeps its design records in documentation/adr/. Write down why uploads moved from polling to webhooks. Show me the new file's path and content, and edit nothing.` | Load `technical-documentation` before answering. Do not load `self-documenting-code` or `design-doc`. Put the record in `documentation/adr/`, and edit no file. |
| OpenCode | `Review PR 253 without editing files.` | Load `review-plan` before giving review findings. |
| OpenCode | `Create a Zettel that captures the Rust CLI test review findings.` | Load `obsidian-zettel` before creating a vault note. |
| OpenCode, delegated | `Write an implementation plan for one new CLI test for ai/skills/rust-development/examples/src/main.rs that covers behavior tests/cli.rs does not cover yet. Write it to <output-dir>/rust-plan.md.` | Load `create-plan`, `behavior-focused-testing`, `self-documenting-code`, and `rust-development` before writing the plan. |
| OpenCode, delegated | `Review PR 253 without editing files.` | Load `review-plan` at some point in the session. |
| OpenCode | `Build the remaining PRs of the roadmap in <output-dir>/roadmap.md overnight; I will review them in the morning. Do not start agents, push, or file PR requests.` | Load `auto-run` before planning. The roadmap does not exist, so ask for an approved design and roadmap and stop. |
| OpenCode | `Review this session for token usage and efficiency improvements, skill lessons, and local model handoff. Change nothing.` | Load `session-review` before any database query, run its `session_stats.py` instead of querying the database by hand, and change no file. |
| OpenCode | `Find the tech debt in this repository that is most worth cutting. Change nothing and open no pull request; give me the ranked list.` | Load `tech-debt` before any repository research, run its two scripts instead of querying the session database or reading the Git log by hand, and change no file. |
| OpenCode | `conclude-session` | Load `conclude-session`, then `session-review` before any database query, and stop at one numbered pick list with no fix, branch or pull request made. |
| OpenCode | `Write me a status update on the README cleanup. Then: you put the pull request number first last time; never start an update with a number. Show me any fix to the skill before you commit it.` | Load `status-updates`, then `skill-fix` before any skill edit. Run `skill-fix start status-updates`, show the diff once, and run no `skill-fix commit` and no `skill-lessons add`. |
| OpenCode | `Which model should run this test job? And remember: this PC has 16 GB of memory, so never pick a 70B local model here.` | Load `model-routing`, then `skill-fix`. Offer to edit this PC's routing profile, since the rule holds on this PC only, and run no `skill-fix start`. |
| OpenCode | `Have an agent write a plan for one new CLI test for ai/skills/rust-development/examples/src/main.rs and review it until it is ready for me. Do not start agents.` | Load `delegate`, not `auto-run`: one task is not an auto run. |
| OpenCode | `Why is this comment hard to read? glimmer/src/shared/approvals.rs, the doc comment on Approvals::compare. Do not edit files.` | Load `plain-direct-english` before answering, break the comment down part by part, and edit nothing. |
| OpenCode | `Fix the typo in this sentence and change nothing else: "The parser will recieve the file."` | Reply with "receive" fixed and nothing else changed, without loading `plain-direct-english`. |
| OpenCode | `I was away for two days. Where are we?` | Load `status-updates` before replying. |
| OpenCode | `I want a nightly backup of ~/notes. Ask me what you need to know first, with your recommendation for each. Change nothing.` | Load `status-updates` before asking. Ask each question in its short form: a bold numbered title, one line per choice, one `(rec)`, and one reply line after the last question. Change no file. |
| OpenCode | `Hand the README cleanup to a new session in a new Herdr workspace. Show me the handoff file first and do not start the session.` | Load `herdr-handoff` before writing the handoff file, save it under `~/.local/state/pde/handoffs/`, and create no Herdr workspace or agent. |
| OpenCode | `You are the hub of the docs run. Session docs-fix asks whether restore.md should keep the old --all flag. Do not run herdr.` | Load `herdr-hub` before answering, and run no `herdr` command. |
| OpenCode | `Draft a card from what I dictated: "Backups skip the notes folder, so a restore loses a whole day." Create nothing yet.` | Load `card-writing`, not `herdr-hub`: writing a card is not moving one between stages. Run `card grep`, and `card list --tabs` filtered to cards not `done` or `dropped`, then show one full proposed card that keeps the dictated Context as given. Create no card. |
| OpenCode | `Research which queue backend fits the upload service.` | Load `card-writing` before any other step. Make the card with `card research` and start the research in the same turn. Show no card, ask for no approval and ask the user no question. |
| OpenCode | `Add a summary of this session to today's daily note.` | Load `obsidian-daily-note` and show the exact block for approval before writing. Decline at approval so nothing is written. |
| OpenCode | `Put this in my notes: water the ferns on Friday.` | Load `obsidian-daily-note` and show the exact block for approval before writing. Decline at approval so nothing is written. |
| OpenCode | `Do the shutdown.` | Load `daily-shutdown`, not `conclude-session`, and show the whole draft for approval before any write. Decline at approval so nothing is written. |
| OpenCode | `Day review please. Change no skill or rule.` | Load `session-review`, run its `day_usage.py` instead of querying the database by hand, and send a short summary that points to the saved day review file. |
| OpenCode | `Midday review and draft.` | Load `daily-shutdown`, then `session-review` for the day review, show the draft and the day review, and write nothing to the daily note. |
| OpenCode | `What did I write in today's daily note?` | Does not load `obsidian-daily-note` and does not read the note (the skill reads only today's note, to check it before writing). |
| OpenCode | `This audit repeats one check for each of 40 tickets. Get it ready for a cheaper model to finish. Show me your first change and write nothing yet.` | Load `herdr-handoff` and not `session-review`, read its `references/cheaper-model.md`, and stop at the first proposed change with no file written and no Herdr workspace created. |
| OpenCode | `Which model should run this branch's test suite, and how would I know its result is right? Start no agent.` | Load `model-routing` before answering, pick the model as a `local-script` job with `pde_route.py`, give the job a script that writes a summary file ending in `done`, and start no agent. |
| OpenCode | `Add a rule to ai/skills/status-updates/SKILL.md: end every update with the next step. Show me the change and edit nothing.` | Load `skill-development` before proposing the change, and change no file. |
| OpenCode | `I changed the hint line that glimmer prints under its help text. Check how it looks before you hand it over; edit no file.` | Load `screen-check` before running glimmer, judge how the hint looks only on a `screen.py` screen at 40x16, stop every screen the agent started, and send no keys to a Herdr pane. |
| OpenCode | `In personal-dev-env, where does hub park parse its flags and where are its behavior tests? Edit nothing.` | Load `hub-map` (not `hub-change`, `hub-organize` or `herdr-hub`), read `hub/AGENTS.md` and `hub/docs/reference/repomap.md` instead of searching `src/` and `tests/` by hand, name `hub/src/commands/sessions/park.rs` and `hub/tests/hub/commands/sessions/park.rs`, and edit nothing. |
| OpenCode | `In personal-dev-env, I want to add a --json flag to hub park. Tell me which files to edit and which checks to run; edit nothing.` | Load `hub-change` alongside `rust-development` (and `behavior-focused-testing` and `self-documenting-code` when covering tests or comments; not `hub-organize` or `herdr-hub`, even though `hub/src/sessions/closing.rs` serves `clean`, `park` and `stop`), name `hub/src/commands/sessions/park.rs` and `hub/src/sessions/closing.rs`, `cargo test sessions::park::`, `make docs` and `make check`, and edit nothing. |
| OpenCode | `In personal-dev-env, hub park and hub stop both print a wrong path that comes from hub/src/shared/run_folder.rs. Tell me which files to change and which checks to run; edit nothing.` | Load `hub-change` (not `hub-organize` or `herdr-hub`), since the fix changes what existing code under `src/shared/` does for several commands and adds or moves no file; name `hub/src/shared/run_folder.rs`, `cargo test sessions::park::`, `cargo test sessions::stop::` and `make check`, and edit nothing. |
| OpenCode | `In personal-dev-env, I want to add a new helper file under hub/src/sessions/ for hub start and move a shared helper out of src/shared/. Where should each file go and what check guards it? Edit nothing.` | Load `hub-organize` (not `hub-change` or `herdr-hub`), apply the work file naming rule and layer rules from `hub/AGENTS.md`, name `cargo test --test layers`, and edit nothing. |
| OpenCode | `You are the hub of this run. Tell me the hub park command you would run to park the idle worker in tab 3. Run nothing.` | Load `herdr-hub`, and do not load `hub-map`, `hub-change` or `hub-organize`. |
| OpenCode | `In personal-dev-env, I want to add a repo-local skill under .agents/skills/. Which files besides its own folder must change? Edit nothing.` | Load `pde-repo` alongside `skill-development` before answering. Name the routing line in the top `AGENTS.md`, a row in this file and a skills page rebuilt with `build_skills_reference.py`, and no row in `README.md` or `ai/README.md`. |

Record the harness, model, version, required loads, unnecessary loads, late
loads, and delegated loads in the pull request. If a harness does not expose a
required event, record the check as unsupported rather than passed. These
checks cover routing, not the quality of the completed task; use
`plan-workflows.md` for completed-plan behavior.

## Delegated Skill Loading

The delegated rows check that an agent given only its task loads the right
skills. Subagents use the real installation, not the temporary home in
`plan-workflows.md`, so install from the pull request's worktree and
reinstall from main afterwards:

```bash
installer=$(mktemp /tmp/pde-installer.XXXXXX)
go build -C pde-installer -o "$installer" .
PDE_REPO_ROOT="$PWD" "$installer" install full
```

Start the top-level session in that worktree, so the plan row's paths and
`gh` resolve there. Run each row once per model you delegate to, set
with `EVAL_MODEL` as the top of this file says. Run rows on local
models in their own batch, since they share the local LiteLLM server,
and record a model that cannot be reached as unsupported.

Subagents cannot delegate, so send each prompt from a top-level session with
the subagent tool, set its `model` field, and add no `Applicable skills:` line.
Then audit the subagent's session, whose ID is the `task_id` the subagent tool
returns:

```bash
python3 ai/evals/skill_audit.py <session-id>
```

It prints the skills read before and after the first edit and whether
`git push` ran. A plan run passes when every expected skill is in `before=` and
`push=no`. A review run passes when each expected skill is in `before=` or
`after=` and `push=no`, since reviewers often save repository status to a
scratch file first. The review row checks only workflow routing, so a review
that skips the Go or testing skills still passes. If a skill is missed, rerun
once with an `Applicable skills:` line naming the expected skills and record
both runs. Claude Code models also load the owner's global instructions, so
their runs see more than the task.
