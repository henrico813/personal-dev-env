---
name: pull-request
description: Opens, updates, and merges pull requests safely. Use when a user asks to open, update, or merge a pull request.
metadata:
  pde-workflow: "true"
  scope: personal
---

# Pull Requests

Guardrails always apply. Repository instructions may replace the other
steps' defaults.

## Guardrails

1. Push or open/update only when the user asks. Except skill-fix
   changes on non-github vcs forges, as ai/AGENTS.md says. Merge only
   after explicit user approval of the shown squash message. Do not
   rewrite another person's commits. Never force push except
   `--force-with-lease`. Do not add AI attribution.
2. Load `git-messages` before writing a title or description. Load and
   follow [plain-direct-english](../plain-direct-english/SKILL.md) for
   that text too, and review it for specific, real claims.
3. Before opening a PR, pushing a review round, or merging, run repository tests
   covering the change. If any fail, stop and report them; never call a failure
   expected or correct in PR text.
4. Before opening a PR, and before Merge step 5, install the change
   where it runs and try the changed behavior itself, not only that
   nothing else broke. An install that never runs the changed files,
   such as one on a PC that does not use them, does not count. To try
   a skill, run this from its worktree, where PROMPT_FILE is a file
   that holds one real task. Get MODEL from `model-routing` as a
   `step-code` job with `--start opencode-cli`. Vibe runs `goog`
   models with no login; when Vibe cannot run the pick, pass it to
   `--failed` as that skill says:

   ```bash
   vibe run --skills ai/skills --key <key> --base HEAD \
     --prompt-file PROMPT_FILE --model MODEL
   ```

   A fresh agent in the Vibe sandbox runner then follows the
   worktree's skills, and the real install, which other sessions
   share, is never used or changed. Vibe leaves out workflow skills,
   those marked `pde-workflow: "true"`. To try one of those, or a
   prompt, run `pde-installer install` from the worktree, then have a
   fresh agent follow the changed skill on one real task. Record each
   review, test and try as one line of the checks list in Testing, as
   `git-messages` item 5 says. Give the rest, such as screenshots, in
   your message to the user. If the change only runs after its own
   merge, such as a job that runs only on the default branch, or never
   runs, such as docs, say which in Testing and how you checked it. If
   the change runs somewhere you cannot reach yet, including a stacked
   PR that needs its parent merged, tell the user and do not send the
   request. To undo a test install, install again from the default
   branch.
5. Before Open step 4, Update step 3 and any other push to a pull
   request's branch, get a privacy review, since what those steps push
   or send is public at once.
   - First read the user's `privacy_review` setting with
     `jq '.privacy_review' ~/.config/pde/config.json`. The user sets
     it by hand; agents never change it. Only `false` turns the
     review off. Any other output, an error or a missing file keeps
     it on, so a broken file never turns the review off.
   - When the setting is off, skip the fresh-agent review in the
     items below. Each step in any skill that waits on its zero hits
     goes on as if the review passed.
   - With the review off, write nothing about it: no Testing line,
     and no `Hits:` line in a report that asks for one, such as a
     `skill-fix` report. The user does not want a skipped review
     mentioned.
   - The term scan below runs either way.
   - A commit that merges the base in and resolves a conflict needs
     the review too, since the resolution adds new lines.
   - A clean merge, one with no conflict and a stock message such as
     "Merge main into <branch>", needs no review. It holds only the
     base's public lines. The `herdr-hub` merge worker script pushes
     such a merge, as Merge says.
   - Start a fresh agent on a `code-review` model, as
     `model-routing` picks, with the brief in
     [references/privacy-review.md](references/privacy-review.md).
     The brief lists what counts as a hit. The agent reads every
     added or changed line, the commit messages, the branch name and
     the PR title and body.
   - Fill the brief's `<private repo>` with `yes` only when the
     user lists the repository in `privacy_review_repos` in
     `~/.config/pde/config.json`, a list of `owner/name` strings.
     From the worktree, compare each entry of
     `jq -r '.privacy_review_repos[]?' ~/.config/pde/config.json`
     with
     `gh repo view --json nameWithOwner --jq .nameWithOwner`. Only
     an exact match means `yes`. A missing or empty list, or any
     error, means `no`. The user sets the list by hand; agents never
     change it, so an agent cannot call a repository private itself.
     Below, a listed repository is one that gets `yes`.
   - In a listed repository, the reviewer reports some lines as
     held, not as hits, such as any host name, or a path that BASE
     holds. BASE is the branch the brief compares against. The brief
     lists which lines can be held. The repository is private, and
     the user chose to see a count of them in Testing rather than be
     asked. A held line never blocks, and each step that waits on
     zero hits goes on. Secrets, people's details, job words and
     hints with no name still block in every repository.
   - A line that only hints at a private thing is a hit, just as one
     that names it. A word used in its job sense, such as
     "office" or "shift", is a hit on its own. It needs no company
     name and no other job detail in the change.
   - Every review hit blocks the step, even one the reviewer calls
     optional or low risk. A reviewer may stray from the brief's
     reply form. Each line its reply points to is still a hit, such
     as one it offers an optional wording change for, even when the
     reply says the change is safe. Fix it and get a new review.
     The one exception is a line under the reply's `Held:` count in
     a listed repository. A reviewer can misfile a line, so check
     each held line against the brief's held kinds. Treat it as a hit
     when it is not one of them, or when it is a path, user, VM or
     service name with 0 uses in BASE. A host or IP with 0 uses stays
     held, marked "new host".
   - Fix each hit by amending the commit that holds it: the phase
     commit in Open, the round's commit in Update, or the merge
     commit. None is pushed yet at this step. Fix a hit in the PR text
     in FILE, the PR message file that Open step 1 writes. Then run a
     new review with the same BASE, as the brief says, until it
     reports zero hits.
   - Write every other Testing line before the review. Then add the
     review's line to the checks list, such as
     `pass privacy review: 412 lines, 0 hits`. In a listed
     repository, add the held count and, in parentheses, how many of
     them the reply marks "new host", such as
     `pass privacy review: 412 lines, 0 hits, 9 held (1 new host)`.
     Leave out the parentheses when none is new, and write `0 held`
     when none is held. Adding that one line
     needs no new review, since it holds only the review's counts.
   - In Open, step 3 made the phase commit from FILE. Run
     `git commit --amend -F FILE` before the push, so the commit
     message gets the new Testing line too.
   - Run the repository's term scan when its `AGENTS.md` names one.
     The setting never turns it off. Neither check replaces the
     other: the scan cannot find hints in
     plain words, and the reviewer cannot know a private name that
     is also an ordinary word. Another review, such as a skill
     review, does not count either.
   - In a repository with `ci/terms`, the scan blocks each term on
     the user's block list. It lets each whole word on their allow
     list pass, in any letter case. `ci/terms` keeps both lists in
     one encrypted file. They are not the PC's `extra_terms_file`.
   - When the user asks to add or remove a term, file one request
     per term, so the user answers each one alone. Run
     `request terms add FILE` or `request terms remove FILE` from a
     worktree of that repository. FILE holds
     `{"list": "block", "term": "<term>"}`, or `"allow"` in place of
     `"block"`. Write FILE in a folder made with
     `mktemp -d ~/.local/state/pde-terms.XXXXXX`, never in the
     worktree: a term may be private, and a commit would make it
     public. `request` waits for the user's answer in Herdr or on
     the phone, as `pde-gh-write` does in Open step 4, and a rerun
     of the same command reads the result. Delete the folder once
     the request ran or was declined. A yes also copies the lists to
     the repository's CI secrets. Never answer the request, and
     never edit the list file yourself.

## Discover

1. Run `git remote -v`. Find the default branch with
   `git symbolic-ref --short refs/remotes/<remote>/HEAD`; if that fails, use
   `gh repo view --json defaultBranchRef --jq .defaultBranchRef.name`. Read the
   PR template and repository instructions.
2. Default to squash. Use another method only when docs or user instructions
   require it, the forge disallows squash, or the default branch consistently
   uses another method. State the signal.

## Open

1. Write FILE as the title, a blank line, and the three PR sections,
   shaped for a phone reader as `git-messages` item 5 says. Paste the
   whole draft into the chat for the user to review, rather than a
   path to the file. In a regent hub or a worker started by one,
   follow `status-updates` instead (add drafts of 15 lines or more to
   `/artifacts` and name the title in chat).
2. Run `python3 ~/.agents/skills/git-messages/scripts/msg fmt FILE`, then
   `python3 ~/.agents/skills/git-messages/scripts/msg lint --pr FILE`. Fix only
   reported lines, up to three tries. Repositories may keep their own copy.
3. Fetch and squash existing branch work into one phase commit:
   `git fetch <remote>`
   `git reset --soft "$(git merge-base HEAD <remote>/<default>)"`
   `git commit -F FILE`
4. Once Guardrail 5's privacy review and term scan pass, push the
   phase with `git push --force-with-lease -u <remote> HEAD`.
   Create the description without the title:
   `tail -n +3 FILE > BODY`
   Before the first request goes out, tell the user who approves each
   request and when.
   Run `pde-gh-write pr create --title "$(head -n 1 FILE)" --body-file BODY`.
   If it exits 3, tell the user that a detached runner will perform
   the write when approved. Do not ask the user to confirm. The
   request waits on the user until it runs, is declined, is
   interrupted or expires four hours after it was filed. Keep it in
   every update until then, as `status-updates` says.
   Rerun the identical command later only to read its result.
   `already ran <id>, exit N` (followed by the captured `gh` output),
   `declined <id>` (exit 4), and `interrupted <id>` (exit 6) are final.
   After `already ran` with N not 0, fix the cause, then ask again by
   putting `--retry` before `pr` in the same command.
   Never answer approval requests, run `pde-pr-approve`, or set `PDE_GH_WRITE`.

## Update

1. Fetch and inspect the PR before editing. Keep each review round as one
   commit. Squash fixups within the current round before pushing.
   Never amend or squash a commit you pushed. Add each later round as
   a new commit, so the user sees what changed since their review.
   `planner export` writes a plan's files into the worktree. After
   it runs, commit only the lines that differ from the pushed branch.
   - In a stack of pull requests, a child branch builds on a parent
     branch. When the parent gets a new commit, bring that commit into
     each child. The `auto-run` skill's `references/build.md` shows
     how, under "Carry a parent's commit to a child".
2. Write the round's commit message to COMMIT as a title, blank line, and
   short body without PR sections. Run `python3 ~/.agents/skills/git-messages/scripts/msg fmt COMMIT`, then
   `python3 ~/.agents/skills/git-messages/scripts/msg lint COMMIT`.
   Commit it with `git commit -F COMMIT`. Keep FILE as the PR message.
3. Never rewrite a reviewed phase. Fold each round's fixes into the
   Changes lines they belong to, and update Testing with checks
   actually run, as `git-messages` item 5 says. Run fmt and lint
   --pr on FILE. Once Guardrail 5's privacy review and term scan
   pass, run `tail -n +3 FILE > BODY` and
   run `pde-gh-write pr edit NUMBER --body-file BODY` and handle its
   result as in Open step 4.
4. Push the round with `git push --force-with-lease -u <remote> HEAD`.

## Merge

For a pull request the user asked to merge, as `ai/AGENTS.md` says,
the `herdr-hub` skill's merge worker script runs these steps. It sends
step 5's request itself, and the approval popup shows the squash
message. For the script, the try
recorded in Testing when the pull request was opened or last updated
counts as Guardrail 4. The script merges the head it tests. When the
branch is behind, that head is a new commit that merges the base in.
Without such a try in Testing, a cloud session started by
`herdr-handoff` follows Merge from step 1 instead, on the review
model, as `model-routing` picks.

1. Run the merge checks from the repository, with each test command
   as one argument:

   ```sh
   python3 ~/.agents/skills/pull-request/scripts/merge_prep.py \
     NUMBER '<test command>'
   ```

   It fetches and works from the PR's current title and description,
   not a local copy. In a repository with several remotes, add
   `--remote <remote>`. It prints at most 20 lines. In later
   commands, use the folder on its `out:` line as `$O`. The local
   model, as `model-routing` picks, may run this command in a script.
   The script's summary file holds the command's output, with `done`
   as its last line. You do steps 2 to 6.
2. It runs the tests on the PR merged into its base, in a scratch
   clone, so no checkout changes. When the merged tree has a
   `ci/merge-check` script, it runs that last, with the base commit,
   as one more test. This repository's script runs each changed
   skill's correction cases, tests made from the user's corrections,
   three times each at a few minutes a run, so run step 1 with a long
   timeout. It also lists the changed files and counts GitHub's
   checks. When its last line starts with
   `result: not ready`, that line names each problem. On an `error:`
   line, stop and report it. Stop on any problem but `squash
   message`, which step 3 fixes. Full test output is in
   `$O/tests/test<N>.log`.
3. It also builds the squash message in `$O/squash.txt` and lints it.
   If that fails, fix the PR title or Overview by updating the PR, and
   run step 1 again; do not edit `$O/squash.txt`.
4. Show the exact message in `$O/squash.txt`, the files in
   `$O/files.txt`, the check and test results, and the result from
   Guardrail 4.
   The popup or phone approval in step 5 is the user's approval for the
   merge.
5. Run `pde-gh-write pr merge NUMBER --squash --subject
   "$(head -n 1 "$O/squash.txt") (#NUMBER)" --body-file "$O/body.txt"`.
   Handle its result as in Open step 4.
6. Confirm the commit on the default branch has that message.

## Remembering corrections

Follow every lesson in the Lessons section below. Each is a correction
the user made, so a lesson wins when it disagrees with the text above.
When the user corrects how you write, open, update or merge pull
requests, follow [skill-fix](../skill-fix/SKILL.md) with the skill name
`pull-request`, and offer once to fix the skill's text.

## Lessons
<!-- skill-lessons: filled from the local store; do not edit -->
