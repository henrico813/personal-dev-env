# pdev Documentation

pdev builds the programs that make coding agents ask you before they
change a pull request on GitHub or anything in another tool. Agents run
`pde-gh-write`, a name of `pde-gh`, instead of `gh` when they write to a
pull request. They run `request` before they change another
tool, such as an issue tracker. You run `pde-pr-approve` to answer a
request in a terminal.

Pick the page for what you need to do:

- Set it up on a new computer:
  [Set up approval](how-to/set-up-approval.md).
- Let agents ask before they change a tool other than GitHub:
  [Add an approval adapter](how-to/add-an-approval-adapter.md).
- An agent is waiting for your answer:
  [Approve or decline a request](how-to/approve-a-request.md).
- A request seems stuck, or nothing happened after you approved:
  [Debug a stuck or unanswered request](how-to/debug-a-stuck-request.md).
- A `pde-x-watch` notice says a program holds too many X windows, or Xorg
  is busy: [Answer an X watch warning](how-to/answer-an-x-watch-warning.md).
- Look up an exact detail, such as a `pde-gh-write` exit code, a popup
  key, or where requests are saved:
  [States, exit codes, and files](reference/requests.md).
- Look up the `request` command's exit codes, registry file, or
  adapter messages:
  [The request command and adapter messages](reference/request-command.md).
- Register the program that changes a tool other than GitHub:
  [Adapter registry files](reference/adapter-registry.md).
- Find the code to change:
  [Where the code lives](reference/code-layout.md).
- Understand why it works the way it does:
  [How a request runs gh once](explanation/request-flow.md) and
  [Why popup and phone answers are safe](explanation/popup-and-phone-approval.md).

Pages in `how-to/` are steps to follow, pages in `reference/` are facts to
look up, and pages in `explanation/` give the reasons. Paths that start with
`internal/` or name `main.go` are inside `pdev/`, paths that start with `~`
are in your home directory, and every other path starts at the top of the
repository.
