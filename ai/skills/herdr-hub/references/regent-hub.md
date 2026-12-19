# Regent hub

Read this when you run as a hub in Pi, an agent program, started by the
`regent` launcher. Regent loads its extension into Pi, which runs `hub
next` for you and masks secrets in tool output. Every other step is the
same as for an OpenCode hub, as SKILL.md says. Each section here
replaces one step, and that step points here:

- Wake on news: how you start `hub next`.
- Card reviewers: how you start card reviewers, since Pi has no
  subagent tool.
- Hand off: the `hub handoff` command you run.

## Wake on news

Regent puts `hub next` in the background for you, and runs it with no
shell, so nothing expands `&`, `&&`, `~` or `$HUB_RUN`. So run `hub next
--run "<run folder>"` as the only command of its bash call, with the run
folder written out in full, and add no `&` yourself. Regent restarts it
only when it ends with no news, at most 3 times a minute. So start it
again after each news line, as an OpenCode hub does. When regent gives
up, `hub next` prints `hub next stopped with no news after 3 restarts in
a minute`, which [hub-next-lines.md](hub-next-lines.md) explains.

## Card reviewers

Pi has no subagent tool, so start the reviewers that `card-writing` asks
for from bash:

1. In a bash call of its own, make a folder with
   `mktemp -d ~/.local/state/card-reviews.XXXXXX`. Note the path it
   prints, since a later bash call cannot read this call's variables.
2. Pick each reviewer's model with `model-routing`'s `pde_route.py`,
   for the job kinds `card-writing` names. Pass
   `--start opencode-cli`, since without a subagent tool you start
   each reviewer with `opencode run`.
3. In one later bash call, start the facts reviewer and the
   new-reader reviewer as `model-routing` says for that start. Start
   each in the background, with its output sent to its own file in
   the folder, such as `> "<folder>/facts.out" 2>&1 &`. In one shared
   output, the two reviews would mix. End the call with `wait`.
4. Read both files once the call ends.
5. Delete the folder when you are done with the reviews.

Set the time limit of the call in step 3, the bash tool's `timeout` in
seconds, to 900 seconds. Pi sets no time limit of its own. The Claude
bridge, the Pi package that runs Claude models, gives a call that sets
none 120 seconds, too short for a review. 900 seconds gives both reviews
room to finish, and still ends a stuck one.

When the time limit ends the call, Pi stops both reviewers. Run step 3
once more. If that call ends the same way, tell the user and start no
more reviewers for that draft.

## Hand off

Pass `--harness` to `hub handoff` every time: `regent`, or `opencode`
when the user wants the next hub in OpenCode. Pass `--harness regent`
even to stay in regent, though that is the default. An older `hub` has
no `--harness` option: called without it, it starts every next hub in
OpenCode, and called with it, it refuses and starts nothing. When it
refuses, you stay the hub: tell the user, who updates `hub` with
`pde-installer update`. To stay in regent, run:

    hub handoff --run "<run folder>" --harness regent \
      <name> <handoff file>

`hub handoff` writes no review handoff for you, since `session-review`
reads only OpenCode sessions. It prints instead:

    no session review: session-review cannot read a pi session yet

So it also leaves out of the new hub's handoff the line that `hub next
--start-reviews` starts your review.
