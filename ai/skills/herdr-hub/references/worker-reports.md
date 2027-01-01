# Reports and waits for a hub's workers

Read this page as a worker that reports to a hub with `hub report`,
before your first report and before you wait on a long job. Read it
by its path, `~/.agents/skills/herdr-hub/references/worker-reports.md`,
since a worker does not load `herdr-hub`. Your handoff or brief names
the run folder and your agent name, which the commands below take.
Write each report in a file in your own scratch folder, then send it
with `hub report`.

## The result header

Start each report file with a result header, so `hub report` saves
your result as a record that code can check. The header is YAML
between two `---` lines, and the report's text follows it:

```yaml
---
status: completed
summary: "Fixed the login timeout"
checks: [{ cmd: "make check", exit: 0 }]
---
```

- Only `status` is required. It is `needs_input` for a question,
  `blocked` for a blocker and `completed` for finished work with a
  check that exited 0. It is `checkpoint` for every other report,
  such as the report of a handoff past the context limit, or of
  finished work that has no check to run, such as research.
- `summary` is one line. `checks` holds the checks your report lists
  as run, each with its command and exit code. Leave `checks` out
  when none ran.
- Send `completed` only when at least one check exited 0, since
  `hub report` refuses it otherwise. When none did, send `blocked`
  if a check failed, else `checkpoint`, and give the reason in
  `summary`. Either way, end your turn right after the report. Never add
  a check only to get through, since the record would then say work
  passed that did not.
- When one check exited 0 and another failed, send `completed` only
  if the report says why the failure does not matter, else `blocked`.
- Keep `summary` and each `cmd` in double quotes, and write `\"` for
  a quote and `\\` for a backslash inside them. YAML cuts an unquoted
  value at ` #` and refuses one that holds `: `.
- `hub report` refuses a bad header with
  `report header: <field>: <problem>` and saves nothing. Fix what the
  line names and send the report again. Never add `--raw` to get a
  refused header through, since it reads no header and records no
  status.

## Where to run hub report

`hub report` also records the files that differ from the default
branch in the linked worktree it runs in. It records none in a main
checkout or outside a repository. So run it as
`cd <worktree> && hub report --run "<run folder>" <file>`, with
`<file>` as an absolute path. A report about no worktree, such as a
question before the first one exists, runs from any folder.

Once the report is saved, `hub report` prints
`report <your agent name> written, <n> lines`. A second line that
starts `worktree not recorded:` means git failed, so no files were
recorded. The failure is git's and not yours to fix. Do not send the
report again.

## Wait on a long job

Wait outside your chat on a long job you start yourself, such as a
build or a test run, so the hub's watch prods you when it ends and
never counts you as stalled meanwhile. A prod is a reminder the watch
types into your pane. First run
`hub wait --run "<run folder>" <your agent name>` with
`--file <summary file> --deadline <minutes>`. Then start the job with
`setsid nohup bash <script> > <log> 2>&1 &`, so it outlives your tool
call, and end your turn. A plain `&` job can end with the tool call.
The script writes its summary file in one step at its end, and the
hub's watch prods you when that file changes or the deadline passes.
