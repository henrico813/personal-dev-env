# What a request's state and a session's request reason mean

Read this when `hub requests` shows state `needs a newer hub` or
`unknown version`, or when `hub status` or `hub clean` gives a reason
that names a request or an approval.

Only state `pending` in `hub requests` waits on the user.

## State `needs a newer hub`

A newer pdev wrote the request file. Here pdev means the programs
that file, answer and run approval requests, such as `pde-gh-write`.
This `hub` does not know the file's version, so the request's real
state is unknown.

1. Read what the row's SESSION waits on with `herdr agent read`, as
   "Waiting on the user" in SKILL.md shows.
2. Tell the user what waits, and that a `hub` update shows the state.

`hub clean` keeps that session for four hours after the file's last
change. `hub clean` and `hub status` give the reason
`request needs a newer hub`.

## State `unknown version`

The file has no version or one no pdev reads. No pdev answers or runs
such a file, so no approval waits in it. Never list it as waiting on
the user.

## A `hub status` WHY that names a request or an approval

- `request in the last hour` means a request finished or has an
  unknown version.
- `approval waits` also covers approved and running requests and an
  unreadable request file. So it alone does not mean the user owes an
  answer.
