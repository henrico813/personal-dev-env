# Send a message later with hub at

To send a message later today, such as when a rule ends at 20:00, store
it with `hub at`:

    hub at --run "<run folder>" 20:00 --to <name>... --file <path>
    hub at --run "<run folder>" 20:00 --all --file <path>

`--all` means every live worker found at that time. A live worker is a
session on a card or one that has reported, and never a hub.
`hub at` prints `at 20:00 to <names>: <stored file>`, and exits 2 for
a time already past today. Delete the stored file to cancel the
message. At that time, `hub next` holds the message for each session
and sends it as it sends other held messages.
