# Hand off when hub watch asks

`hub watch`, run on each PC outside every chat, types an ask into
your idle pane once your context passes 150k tokens, if you run in
OpenCode and are not a hub. It asks again at each 20k more, in case
you missed one. Hand off at once with no yes, as each turn past the
limit costs more and the user may not be watching:

1. Write the handoff file as Write the handoff file says.
2. Name the new session after yours: raise the last number of your
   name by one when it ends in a number, or add `-2` when it ends
   with no number, so `demo-007-impl` becomes `demo-007-impl-2`
   and `demo-007-impl-2` becomes `demo-007-impl-3`.
3. Start it in a new tab beside yours, on your model and reasoning
   effort, as `model-routing` says for a successor. `<folder>` is the
   run folder your handoff names, else `~/.local/state/pde/handoffs`.
   Always pass `--run`, since without it `hub launch` may take the
   folder of a hub you do not work for:

       hub launch <new name> <handoff path> --successor --run <folder>

4. When a hub runs, report the new name and the handoff path with
   `hub report`, as the handoff you were started from says.
5. End your turn with one line that names the new session and its
   handoff. On a card, `hub clean` closes your tab once the new
   session works on the card.

Just end your turn instead when you already started a successor,
your work is done, or your card is done or dropped. When your
brief or a skill you follow says what to do near your context limit,
as an auto run's worker brief does, do that instead.
