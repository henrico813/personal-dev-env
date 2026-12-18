# Card reviewers from bash

Read this when you start the reviewers that `card-writing` asks for
and your program has no subagent tool, as in a regent hub.

1. In a bash call of its own, make a folder with
   `mktemp -d ~/.local/state/card-reviews.XXXXXX`. Note the path it
   prints, since a later bash call cannot read this call's variables.
2. Pick each reviewer's model with `--start opencode-cli`, as
   `card-writing` says.
3. In one later bash call, start the facts reviewer and the
   new-reader reviewer as `model-routing` says for that start. Start
   each in the background, with its output sent to its own file in
   the folder, such as `> "<folder>/facts.out" 2>&1 &`. In one shared
   output, the two reviews would mix. End the call with `wait`.
4. Read both files once the call ends.
5. Delete the folder when you are done with the reviews.

Set the time limit of the call in step 3, its `timeout` setting, to
900 seconds. Pi sets no time limit of its own. The Claude bridge, the
Pi package that runs Claude models, gives a call that sets none 120
seconds, too short for a review. 900 seconds gives both reviews room
to finish, and still ends a stuck one.

When the time limit ends the call, Pi stops both reviewers. Run
step 3 once more. If that call ends the same way, tell the user and
start them no more.
