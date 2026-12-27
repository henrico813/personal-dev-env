# pdev Documentation

pdev builds the programs that make coding agents ask you before they
change a tool, such as a pull request on GitHub. Each tool is registered
with an adapter program, which prepares and runs its changes. You run
`pde-pr-approve` to answer a request of any tool in a terminal. Every
registered tool's request is the same kind, GitHub's included. Agents
file one with `request TOOL ACTION FILE`. `pde-gh-write`, a name of
`pde-gh`, files one from a `gh pr` command line, so agents run it
instead of `gh` when they write to a pull request.

Pick the page for what you need to do:

- Set it up on a new computer:
  [Set up approval](how-to/set-up-approval.md).
- Let agents ask before they change a new tool:
  [Add an approval adapter](how-to/add-an-approval-adapter.md).
- An agent is waiting for your answer:
  [Approve or decline a request](how-to/approve-a-request.md).
- A request seems stuck, or nothing happened after you approved:
  [Debug a stuck or unanswered request](how-to/debug-a-stuck-request.md).
- A `pde-x-watch` notice says a program holds too many X windows, or Xorg
  is busy: [Answer an X watch warning](how-to/answer-an-x-watch-warning.md).
- Look up an exact detail, such as an exit code, a popup key, or where
  requests are saved:
  [States, exit codes, and files](reference/requests.md).
- Look up the `request` command's exit codes, status lines or adapter
  messages:
  [The request command and adapter messages](reference/request-command.md).
- Register the program that changes a tool, as the installer does for
  GitHub:
  [Adapter registry files](reference/adapter-registry.md).
- Find the code to change:
  [Where the code lives](reference/code-layout.md).
- Understand why it works the way it does:
  [How a request runs gh once](explanation/request-flow.md), which
  follows a GitHub request, and
  [Why popup and phone answers are safe](explanation/popup-and-phone-approval.md).

Pages in `how-to/` are steps to follow, pages in `reference/` are facts to
look up, and pages in `explanation/` give the reasons. Paths that start with
`internal/` or name `main.go` are inside `pdev/`, paths that start with `~`
are in your home directory, and every other path starts at the top of the
repository.
