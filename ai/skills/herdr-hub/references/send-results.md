# What hub send prints

Read this when `hub send` prints anything other than `sent <name>` or
`held <name>: <why>`, or exits 1.

- A message to a parked session prints
  `reopening <name>; held until it starts`.
- A message to a session that handed off goes to the newest live
  session on its card, and prints
  `sent <new name> (<name> handed off to it)`. The message was sent,
  as with `sent <name>`.
- `hub send` exits 1 with `not sent` when Herdr turned the message
  down or the session is gone, and with `unsure` when it may have
  arrived. For `not sent`, check the session with `hub status`, and
  send again once it runs. For `unsure`, read the pane's last 40
  lines with
  `herdr agent read <name> --lines 40 --source recent-unwrapped`, then
  delete the `.sending` file it names and send again only if the
  message did not arrive.
