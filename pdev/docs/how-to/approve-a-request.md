# Approve or Decline a Request

Use this when an agent waits for your approval to change a tool, such as
to write to a pull request. Its command prints a line that says it waits
for approval, such as one that starts with
`pde-gh-write: waiting for approval` or
`request: waiting for the user to approve`; the long ID in that line
names the request. Every popup key is in the
[reference](../reference/requests.md#herdr-popup), and the reasons for the
safeguards are in
[Why popup and phone answers are safe](../explanation/popup-and-phone-approval.md).

## In the Herdr Popup

1. Read the first lines. They say what is asked and of what, then where
   it is, the Herdr workspace and agent, and its subject, such as a pull
   request's number, repository and title. For a pull request write,
   the first line also lists the command's options. The start of the
   change follows, such as the text a comment will post.
2. To read the whole request, type `v`. It opens in `less`; press `q` to
   come back.
3. To see what the agent is doing first, type `g`. The popup closes and
   Herdr moves to the agent's pane.
4. Tap APPROVE or DECLINE, then tap the same button again. Or type `yes`
   or `no` and press Enter.
5. After a decline, the popup asks why. Type a short comment, up to 200
   characters, and press Enter; the agent sees it when it reruns its
   command. To skip it, press Enter with nothing typed, or tap SKIP. The
   phone has no comment yet; a decline there sends none.

To set a request aside without answering, press `q`. It keeps
waiting but no longer opens on its own. To bring it back, press `prefix+a`
(Ctrl+b, then a) in Herdr, or have the agent rerun the command.

A notification titled `Approval on HOST` names the computer that
asked and, when the popup opened, its workspace. When the request shows a
tool name, the title starts with that name. If `HOST` is another
computer, select that computer in Herdr, then go to that workspace.

Herdr shows one popup at a time. If a notification says
`Approval waiting: answer the popup in NAME`, an unanswered popup in that workspace
holds the other requests; Ctrl+b, then a, closes it and opens them in
front of you. See
[If another popup is open](debug-a-stuck-request.md#6-if-another-popup-is-open).

## When the Request Is on Another Machine

Each machine keeps and answers its own requests. With nothing waiting
here, `prefix+a` checks the other saved Herdr machines and says where
requests wait, such as `Office: 1 waiting in` and `notes`. A request
dismissed there counts too. To answer it, select that machine in
Herdr, in the sidebar or with the machine switcher on the phone, and
press `prefix+a` there.

`Office: not reachable` means the check failed or took over 20
seconds, so requests may still wait there. Check from here with
`herdr --machine Office pane list`.

## On the Phone

Answer the question in the Moshi app. The phone shows only the first
lines, not the change itself, so use the popup or a terminal when its
text matters.

For an agent in Herdr, the question reaches the phone 30 seconds after
the request, and only if you have not answered by then. A rerun in
Herdr of a request first made outside Herdr waits the same way, though
no popup shows. A
card answered elsewhere after it arrived stays on the phone and later
shows "timed out"; answering it changes nothing.

## In a Terminal

1. Copy the request ID from the agent's `waiting for approval` or
   `waiting for the user to approve` line, or from the `id:` line that
   `v` shows in the popup.
2. In a terminal you type into yourself, not through an agent, run
   `pde-pr-approve ID`.
3. Read the request in `less`, then press `q`.
4. At `Approve this request?`, type `yes` or `no` and press Enter.

## In Regent

Use this in a hub in Regent, the Pi extension hubs run in, to answer
without leaving the chat, such as on the phone.

1. Type `/qa` in the chat. It lists each pending request on one line,
   with its time left and its summary.
2. Move to a request with `j` and `k`, then press Enter. Regent hands
   the pane to `pde-pr-approve` and passes it only the request's ID.
3. Read the request in `less`, then press `q`.
4. At `Approve this request?`, type `yes` or `no` and press Enter.

You type the answer yourself. `/qa` is a command you type, not a
tool the hub's agent can call. Once you answer yes or no, the list
shows again without the request, and closes when nothing is pending.

`/qa --help` lists every key.

## Decline a Request You Do Not Recognize

Requests from every agent on this computer show up in the same popup and
on the same phone, so one may not be from the agent you are watching. If
you did not expect it, decline it.

## When the Agent Reports Exit 3

This section is about `pde-gh-write`, which files GitHub's requests.
Another tool's command has its own exit codes and messages.

Exit 3 means no one answered within 90 seconds. The request still waits:
answer it as above, and the runner starts the change within a second of
your approval. When the agent runs the same command again, it prints
`pde-gh-write: already ran ID, exit N`, where `N` is the exit code of
`gh`, and what `gh` printed, such as the new PR's address. When `N` is
not 0, the agent can ask again by putting `--retry` before `pr`, and
you see the request as a new one.

The `request` command exits 3 the same way, and the same runner starts
the change within a second of your approval. When the agent runs the
same command again, it prints the adapter's output. When the run failed
and changed nothing, the agent can ask again by putting `--retry` before
TOOL. Every exit code of `request` is under
[Exit codes](../reference/request-command.md#exit-codes).
