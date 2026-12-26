# Add an Approval Adapter

Use this to make agents ask you before they change a tool, such as an
issue tracker. An agent runs `request TOOL ACTION FILE`. pdev hands the
request to the tool's adapter, a program you write and register. The
adapter builds a card, a short summary of the change for you to approve.
pdev shows the card in the Herdr popup. Once you approve, the adapter
makes the change. Every tool is added this way. GitHub is one registered
tool: the installer writes its registry file, and
`pde-gh approval-adapter` is its adapter program.
The steps below register an adapter for a demo tracker, a file named
`issues.txt`, and try it once.
Every exit code and message field is in the
[reference](../reference/request-command.md).

Set up approval first, as in [Set up approval](set-up-approval.md).

## Try the Demo Tracker

1. Save this program as `~/.local/bin/demo-tracker-adapter`, then run
   `chmod +x ~/.local/bin/demo-tracker-adapter`. pdev starts it with
   `prepare` to build the card, and with `run` to make the change after
   you approve.

   ```python
   #!/usr/bin/env python3
   """Approval adapter for a demo tracker, the file issues.txt."""
   import json
   import sys


   def prepare(message):
       issue = message["input"]
       if not isinstance(issue, dict):
           return {"refused": "the request is not a JSON object"}
       if not issue.get("title"):
           return {"refused": "the issue has no title"}
       card = {
           "tool": "Demo tracker",
           "action": "create issue",
           "where": "issues.txt",
           "subject": issue["title"],
           "preview": {"text": issue.get("body", "")},
           "full": issue["title"] + "\n\n" + issue.get("body", ""),
           "risk": "normal",
           "phone": "none",
       }
       return {"payload": issue, "card": card}


   def run(message):
       title = message["payload"]["title"]
       try:
           issues = open("issues.txt", "a")
       except OSError as error:
           return {"exit": 1, "unchanged": True, "output": f"{error}\n"}
       with issues:
           issues.write(title + "\n")
       return {"exit": 0, "output": f'added "{title}" to issues.txt\n'}


   message = json.load(sys.stdin)
   reply = prepare(message) if sys.argv[1] == "prepare" else run(message)
   print(json.dumps({"protocol": 1, **reply}))
   ```

2. Register it. Each file in
   `${XDG_CONFIG_HOME:-$HOME/.config}/pde/approval-adapters.d/` names one
   tool and its program's absolute path:

   ```bash
   dir="${XDG_CONFIG_HOME:-$HOME/.config}/pde/approval-adapters.d"
   mkdir -p "$dir"
   printf '{"tool": "demo-tracker", "program": "%s"}\n' \
     "$HOME/.local/bin/demo-tracker-adapter" > "$dir/demo-tracker.json"
   ```

3. In a Herdr terminal, make a new folder, go into it, and save this
   request as `bug.json`:

   ```json
   {"title": "Login button does nothing", "body": "Clicking Log in on the app's start page does nothing."}
   ```

4. Ask for approval:

   ```bash
   request demo-tracker create-issue bug.json
   ```

   It prints a line that starts with
   `request: waiting for the user to approve`, followed by the
   request's ID. The popup shows the demo tracker's card. Herdr also
   shows a notification titled `Demo tracker approval on HOST`, which
   takes its name from the card's `tool` field, not the registry's.
   Approve it as in
   [Approve or decline a request](approve-a-request.md). The command
   prints `added "Login button does nothing" to issues.txt` and exits 0.
   If you take more than 90 seconds, the command exits 3 instead. The
   runner, `pde-pr-approve --pde-runner ID` in the process list, still
   runs the change when you approve, and the rerun in step 5 prints its
   result.

5. Run the same command again in the same folder. It prints
   `added "Login button does nothing" to issues.txt` again and exits 0
   without starting the adapter, so `issues.txt` still holds one line.
   `${XDG_STATE_HOME:-$HOME/.local/state}/pde/approval-runs.log` has one
   line for the run in step 4, with the request's ID and `demo-tracker`.
   Reruns read the result until 4 hours after the run. After that, the
   same command asks you again, and a second yes adds a second line to
   `issues.txt`.

6. If the request still waits, decline it first. Then remove the demo
   adapter's registry file and program:

   ```bash
   rm "${XDG_CONFIG_HOME:-$HOME/.config}/pde/approval-adapters.d/demo-tracker.json"
   rm ~/.local/bin/demo-tracker-adapter
   ```

   Last, delete the folder you made in step 3.

## Write Your Own Adapter

Start from the demo and keep these rules:

- Prepare only reads. It may look up current values to show on the
  card, but it must not change the tool, since you have not said yes.
- Check the request in prepare, and build the card and the payload from
  the same input. Any agent can write a request file, and pdev checks
  only that it is JSON. The adapter of GitHub, one registered tool,
  builds the text it shows and the command it runs from the same `gh`
  arguments, and runs the checkout's `ci/scan` check itself.
- Put everything the change does in the card's `full` text, since that
  is the text you approve. Put everything run needs in `payload`. Run
  gets the saved payload and never reads the request file again.
- Reply `refused` with a reason when the agent must fix the request. The
  agent then gets exit 2, and pdev saves nothing.
- Make the change once in run. Do not retry inside run after a partial
  write. On a failed run, set `unchanged` only when you know the tool did
  not change. The agent can ask again with `--retry` only after a run
  marked `unchanged`. The demo sets it when it cannot open `issues.txt`,
  which gives the agent exit 5.
- Make the program exit 0 even when the change fails, and report the
  failure in the reply's `exit` field. pdev treats the program as failed
  when it exits nonzero, replies with bad JSON, or replies late: after 15
  seconds for prepare, or 10 minutes for run. A failed prepare gives the
  agent exit 1. A failed run gives exit 6, since the change may have
  happened.
- Name the tool with 1 to 32 lowercase letters, digits, `.`, `_` and
  `-`. The name starts with a letter or digit. A registry file with any
  other name stops every tool's requests, with an error that names the
  file and says `tool "NAME" must be 1 to 32 lowercase letters`. Use
  each name in only one registry file. The installer's `github.json`
  already uses `github`.
- A program that does other jobs can also be an adapter. Add
  `"args": ["approval"]` to its registry file, and pdev starts it
  as `PROGRAM approval prepare` or `PROGRAM approval run`. `pde-gh` is
  registered this way, with `approval-adapter`.

## Keep a Run Short

Keep a run to about 30 seconds, even though pdev allows 10 minutes, for
these reasons:

1. The agent's command waits up to 90 seconds for your answer.
2. When you approve within that wait, the agent's command usually runs
   the change itself. After the wait, the runner runs it.
3. Agent tools often kill a command after about 2 minutes. A yes at the
   end of the wait leaves the run about 30 seconds before that kill.
4. If the kill comes first, the run goes on, but its reply is lost.
   Reruns then exit 6, even when the change worked.
