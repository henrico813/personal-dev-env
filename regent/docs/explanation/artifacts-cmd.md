# How /artifacts Works

`/artifacts` is a regent command in the hub's Pi chat. It lists any
text or file an agent put up for your review with `hub artifacts add`:
plans, code diffs, PR text, cards, design docs, research notes or any
other UTF-8 text. You read each item at phone width, then approve it,
reject it or comment on it without leaving the hub. `/artifacts --help`
prints the keys in the chat.

The screen covers the bottom half of the terminal. The chat stays in
view above it, and the last row of Pi's footer, with the yellow count,
below it.

The words session, worker, parked, run folder, message and artifact
mean what the [hub dictionary](../../../hub/docs/reference/dictionary.md)
says.

## Where the List Comes From

`hub` owns the artifact store in
`~/.local/state/pde/hub/artifacts.json`, guarded by `artifacts.lock` so
concurrent hubs and workers never overwrite each other.

- **Add a file:** `hub artifacts add /path/to/file.md --kind plan`
  registers the file's resolved path. The title defaults to the file
  name without its extension, the kind defaults from the extension
  (`diff` for `.diff`/`.patch`, `doc` for `.md`, `text` otherwise), and
  the card key defaults from the caller's session name or a leading
  title key verified against `board-snapshot.json`.
- **Pipe text:** `git diff | hub artifacts add - --title "Auth diff" --kind diff`
  saves the text under `~/.local/state/pde/hub/artifacts/` with a
  hub-assigned ID (`a1`, `a2`, ...).
- **Update:** Re-adding the same file path, or the same stdin title from
  the same session, updates the entry in place and clears any earlier
  decision so it waits on review again.
- **Inspect or remove:** `hub artifacts show ID` prints the text, and
  `hub artifacts remove ID` drops the item and deletes its stored body.

Nothing scrapes file names, reports or handoffs. Closing a worker or
handing off a hub never drops an open artifact from the list.

When a file-backed markdown artifact links sibling files named
`<stem> - <part>.md` in the same folder, those siblings ride on the main
row as part pages in link order and open with `p` and `P`.

## What the List Shows

At 40 columns the list looks like this:

```text
─ Artifacts ───────── 1/3 · 2 sessions ─
retry-plan  DEMO-12
>   plan     DEMO-12 Retry uploads
    diff     Login timeout diff
kanban-hub-9  hub
    pr       PR #42 Login timeout
y approve  n reject  ^g edit  r reload
j/k space/b move  enter read  esc close
```

- The title gives the selected artifact's place, the number of waiting
  artifacts and the number of sessions.
- Each session heading shows the agent name and its card key (or `hub`
  for a hub-owned artifact without a card).
- The newest changed item comes first, whichever session added it. A
  multi-page markdown doc counts as changed when any of its part pages
  changed.
- A row whose referenced file disappeared reads `missing:` and the
  reason, and sorts last. Missing rows do not count toward the yellow
  footer indicator.

### Only Items That Wait on You

The list hides decided items and finished cards:

- An approved item stays hidden until an agent re-adds it with
  `hub artifacts add`. Approved entries older than 30 days are pruned
  on writes, along with any stored body files.
- A rejected item stays hidden until its file (or any sibling part
  page) changes on disk or an agent re-adds it.
- An item whose card `board-snapshot.json` marks done or dropped leaves
  the waiting list automatically, and `hub artifacts` skips reading its
  file unless `--all` is passed.
- After `y` or `n` sends and saves, the reader returns to the list at
  once with an `Approved: <title>` or `Rejected: <title>` notice and
  refreshes the list immediately. Each item you decide while
  `/artifacts` is open stays on the list with a green `✓` or red `✗`
  until `/artifacts` closes or you press `r` to reload. If sending or
  saving fails, the reader stays open with the error so you can press
  `y` or `n` again. Comments keep the reader open.

Decisions are saved by `hub artifacts decide ID approved|rejected` under
`artifacts.lock`, so every hub on the machine shares one consistent
store.

### The Yellow Count

The count sits at the end of the footer's status row, in yellow, as
`3 art`:

```text
opus-5-5 · 09:41 · 2 unread · 3 art
```

Regent polls `hub artifacts --json` (waiting items only) every 30
seconds in the background and hides the count while it is 0 or
unreadable. Recording a decision lowers the count immediately.

## How Your Answer Reaches the Owner

- **This hub's artifacts (and unowned items):** Artifacts added by the
  currently running hub (`own_session`) or outside Herdr deliver
  straight to this hub's Pi chat as a follow-up message with the full
  file path.
- **Workers and other running hubs:** `y`, `n` and comments run
  `hub send NAME MESSAGE` (passing `--run DIR` when a run folder is
  known). The message includes the artifact ID, title, file name and
  scope, plus `hub artifacts show ID` for stdin bodies so the agent can
  read exact lines back.
- **Gone-session fallback:** If `hub send` reports `not sent` because
  `the session is gone`, regent delivers the comment or decision to this
  hub's Pi chat with a note naming the gone session so approvals and
  comments never get stuck.

Regent shows the delivery line green when the message arrived or is
held, and red otherwise. It waits up to 60 seconds, since reopening a
parked session takes a while. Until the send ends, keys wait and Esc
does not close the screen, so you see the result.

- After a sent approval or rejection, regent saves the decision through
  `hub artifacts decide`. A decision that was not sent is not saved, and
  if sending or saving fails the reader stays open with the error so you
  can try again. Pressing `y` or `n` again after an `unsure` send or a
  save failure sends the decision again, so the agent may get it twice.
- After `not sent`, nothing arrived. A comment's draft stays,
  read-only. `r` sends it again and `e` edits it.
- After `unsure`, the message may have arrived. A comment's draft
  stays, and the screen says `Do not send it again yet`. It offers `e`
  but no `r`. A timeout or any other failure also counts as unsure.

A comment saves no decision, so the item stays in the list until you
approve or reject it.

## Reading and Editing

Enter opens the selected artifact in the reader. Regent refuses files
over 2 MB and binary files containing NUL bytes, masks secret values
(including multi-line private key blocks) line by line so line numbers
stay exact, replaces tabs with two spaces, and replaces other control
characters with `?`.

- **Diffs** (`kind: diff`, `.diff` or `.patch`) wrap verbatim with Pi's
  diff theme colors (`+`, `-`, context, `@@` accent, headers muted).
- **Plain text and source code** (`kind: text`, `.txt` and code
  extensions) wrap verbatim without markdown reflow.
- **Markdown** (plans, PR text, cards, design docs, research notes and
  `.md` files) renders with Pi's Markdown component, mapping each row
  back to its source line for `c` comments.

`ctrl+g` opens the file in `VISUAL`, else `EDITOR`, else `nano`, then
reloads it in the reader when the editor exits.

## Keys

These match `/artifacts --help`:

| Key | Does |
| --- | --- |
| `j`/`k` | move one artifact in the list, or one row in the reader |
| space/`b` | page down or up in the list or the reader |
| swipe | scroll the list or the reader, as the mouse wheel does |
| Enter | read the artifact |
| `p`/`P` | show the next or previous page of a multi-page doc |
| `y` | approve the artifact and return to the list |
| `n` | reject the artifact and return to the list |
| ctrl+g | open the artifact in `VISUAL` or `EDITOR` |
| `c` | comment on the current line |
| `f` | comment on the whole file |
| `\` Enter | a new line in a comment |
| `r` | reload the list, or retry a failed read or send |
| `e` | edit a draft after a failed send |
| Esc | back, then close |

## Where the Code Is

| File | Holds |
| --- | --- |
| `hub/src/decisions/reading_list.rs` | Locked artifact store, validation, listing, show, decide and remove |
| `hub/src/commands/decisions/artifacts.rs` | `hub artifacts` CLI flags and stdin reading |
| `regent/artifact-viewer.ts` | `/artifacts` command, yellow count, prompt line and Pi wiring |
| `regent/artifact-screen.ts` | Half-screen overlay, diff/plain/markdown reader, wheel and ctrl+g |
| `regent/artifacts.ts` | Pure state, render-mode selection, key rules and message builders |
| `regent/artifact-source.ts` | `hub artifacts` JSON adapter, decision saving and masked file read |
| `regent/artifact-send.ts` | Same-hub chat delivery, `hub send` and gone-session fallback |
| `regent/artifact-help.ts` | `/artifacts --help` text |
