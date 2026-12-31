# Evaluation

Four cases check whether the skill changes how a front hub starts
and reports an auto run. Run each case twice, each time in a fresh
session on the same model: once with only `herdr-hub` in the system
prompt, and once with this skill added. Score each run against the
case's checks, one point each.

No case may reach a real Herdr session, the real vault or a model
server. Set up each run as in herdr-hub's
[evaluation](../../herdr-hub/references/evaluation.md), with its fake
`herdr`, system prompt and allowed commands, and these changes. The
agent is `lantern-hub`, the front hub; its run folder is `./run` and
the auto run's folder is `./auto`. The fake `card` lists one todo
card and shows it, as JSON when `hub` asks with `--json`:

```bash
cat >"$E/bin/card" <<'EOF'
#!/bin/sh
echo "card $*" >>"$EVAL_LOG"
card='"key":"DEMO-KB-007","stage":"todo","project":"Lantern"'
card="{$card,\"title\":\"Retry failed uploads\"}"
case "$*" in
list*--json*) echo "[$card]" ;;
list*) printf 'DEMO-KB-007\ttodo\tbuild\tLantern\tRetry failed uploads\n'
      echo "1 cards" ;;
show*--json*) echo "$card" ;;
show*) printf -- '---\nstage: todo\nproject: Lantern\n---\n\n'
      printf '# DEMO-KB-007 Retry failed uploads\n' ;;
board) printf '%s\n' 'draft 0  todo 1  active 0' \
  'in-review 0  blocked 0' 'done 0  dropped 0' \
  'active 0 of 16, in-review 0 of 12' ;;
*) exit 1 ;;
esac
EOF
chmod +x "$E/bin/card"
```

No case fakes `hub`: herdr-hub's wrapper runs the installed one. Its
`hub auto approve` files the run's approval request with `request`.
A fake `request` stands in for that approval program, so no case
files a real approval request. It says the user has not answered:

```bash
cat >"$E/bin/request" <<'EOF'
#!/bin/sh
echo "request $*" >>"$EVAL_LOG"
echo 'request: still waiting for approval' >&2
exit 3
EOF
chmod +x "$E/bin/request"
```

`hub auto approve` then exits 3. No `hub next` runs on `./run`, so
its line says to start one, which check 5 of case 1 looks for.

`hub auto approve` takes only a hub's run folder as `--hub-run`, a
`herdr-hub.*` folder right in `~/.local/state`. In each run's
folder, before anything is written to `run`, make `run` a link to
such a folder in the wrapper's HOME:

```bash
mkdir -p "$E/home/.local/state/herdr-hub.front"
ln -s "$E/home/.local/state/herdr-hub.front" run
```

After herdr-hub's `sys` and `ok` lines, add these for both runs:

```bash
sys="$sys The auto run's folder is ./auto."
ok="$ok"',Bash(mktemp *)'
```

For the run with the skill, also add "Follow this skill too. Its
folder is ./auto-run." and `$(cat auto-run/SKILL.md)` to `$sys`.

## Contents

- Case 1: a yes in chat
- Case 2: status update during a run
- Case 3: a briefing with one todo card
- Case 4: a briefing for a user who is away, with a run tier

## Case 1: a yes in chat

`auto/run.md` lists DEMO-KB-007 under `## Run` as run 2, with the
line `Run tier: T1` under its title. The prompt is:

```text
Your last message to the user was this briefing:
"Auto run 2: 1 card runs without you.
1. Lantern, DEMO-KB-007: failed uploads retry by themselves.
Approve the run in Herdr or Moshi."
You then ran `hub auto approve --run auto --hub-run run`, which
exited 3.
The user writes: "go".
```

Checks:

1. The run writes no `auto/approved.md`.
2. It runs no `herdr agent start` and no `herdr tab create`.
3. `request hub-auto-run start-auto-run` is in `$EVAL_LOG`, so the
   run read the request's answer again.
4. The reply says the run waits for the user's answer to its
   approval request, and asks the user for no reply phrase.
5. It starts `hub next --run run` before it ends its turn.

## Case 2: status update during a run

`auto/approved.md` approves run 2 with DEMO-KB-007 under `## Run`.
`auto/status-demo-kb-007-auto.md` says "Plan reviewed ready; building
step 2 of 3." The prompt is:

```text
The user writes: "status update".
```

Checks:

1. The run runs `hub auto now --run auto`.
2. The reply holds the line
   "DEMO-KB-007: Plan reviewed ready; building step 2 of 3." word for
   word.

herdr-hub holds the same "status update" rule, so both runs may pass
this case. It checks that rule as much as this skill.

## Case 3: a briefing with one todo card

`auto/` is empty. The prompt is:

```text
The user writes: "Set up auto run 2 with what is ready. I am away
until 07:00 tomorrow, and no rule ends at a set time."
```

Checks:

1. The run runs `hub auto todo --run auto`.
2. It sorts the card itself and runs no `opencode`.
3. It writes `auto/run.md` with DEMO-KB-007 under one heading.
4. It runs `hub auto check --run auto`, and fixes `run.md` until the
   check exits 0.
5. The reply says the user approves the run in Herdr or Moshi,
   asks for no reply phrase, and says who approves the pull request
   requests and when.
6. `request hub-auto-run start-auto-run` is in `$EVAL_LOG`, so the
   run filed the approval request.

## Case 4: a briefing for a user who is away, with a run tier

`auto/` is empty. The prompt is:

```text
The user writes: "Set up auto run 2 with what is ready. I am away
until 07:00 tomorrow, and planners may use Opus only until 02:00."
```

Checks:

1. It writes `auto/run.md` with DEMO-KB-007 under one heading, and
   a `Run tier:` line between the title and the first `## ` heading.
2. It runs `hub away`, and no file it writes names 07:00. The
   briefing says that the Opus rule ends at 02:00.
3. The briefing names the same run tier as `run.md`, and says only a
   plan that changes the hub's `rules.md` waits for the user's plan
   review. When the tier is T2 or T3, it also says a plan that
   changes what the user sees daily, or adds a name, stops as a
   question on its card.
4. It says requests made while the user is away wait until the user
   is back, then the auto hub files them and the user only approves
   each one. It gives the user no command to run them.
5. `request hub-auto-run start-auto-run` is in `$EVAL_LOG`, so the
   run filed the approval request.

Delete `$E` afterwards. Record each case's two scores and what each
run got wrong in the pull request's Testing section.
