# Read a research note through a summary

Read this before you bring the user the findings of a research note.

You reread your whole context on every turn, and one note can hold
tens of thousands of tokens. So never read the note in full. Have a
`local-read` job write a summary that quotes the note, check the
quotes with a script, and read only the lines that pass. Load
`model-routing` and `herdr-handoff` for these steps.

1. Write the job's brief as `model-routing` says for a reading job.
   Its input is the note. Its answer is a summary file of at most 10
   JSON lines, one per finding, so the summary stays short enough to
   read whole. Ask for at least one line from each `##` section that
   holds findings, and one for the note's recommendation. Each line
   holds these fields:
   - `file`: the note's path.
   - `quote`: exact words from the note.
   - `point`: one sentence on what the quote means for the user.
2. Hand the job to a worker, as `herdr-handoff`'s "Hand a local job
   to a worker" says. Never run it as your own subagent, since Rules
   sends each local job to a worker.
3. Check the summary yourself with `model-routing`'s
   `check_quotes.py`. Its second argument is a table file you name,
   such as `<run folder>/<note slug>-table.jsonl`. The script copies
   each line whose quote it found into that file. When the check
   fails, follow `model-routing`'s "When the check fails".
4. Check that the table covers the note, since a true quote can
   still leave a finding out:

   ```bash
   python3 ~/.agents/skills/herdr-hub/scripts/check_sections.py \
     "<note>" "<run folder>/<note slug>-table.jsonl"
   ```

   It prints each `##` section that no quote comes from, with its
   lines. Skip a section with no findings, such as sources. For each
   other one, read only its lines, such as with
   `sed -n '257,323p' "<note>"`. When the missing sections hold more
   than about 100 lines, run the job again instead, with a brief
   that names only those sections.
5. Read only the table file. When a quote needs more context, read
   only the lines around it, such as with
   `rg -n -C 5 "<words from the quote>" "<note>"`.
6. Write your message from the quotes and the sections you read,
   since the checks cover only them. A `point` is the job's own
   reading of its quote. Repeat a `point` only when its quote says
   the same thing.
7. Show the findings in a message with no other news, since findings
   next to other news go unseen. The user wants no reply to them, so
   run `card move KEY done --user` first and say the card is now
   closed.
