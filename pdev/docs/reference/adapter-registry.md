# Adapter Registry Files

An adapter prepares and makes the changes to one tool, such as an issue
tracker. The registry tells pdev which program is the adapter of each
tool. It is the `*.json` files in
`~/.config/pde/approval-adapters.d/`, or in
`$XDG_CONFIG_HOME/pde/approval-adapters.d/` when that variable is set.

Each file registers one tool, and no tool has an adapter without a
file. `pde-installer install full` writes `github.json`, which names
`~/.local/bin/pde-gh` as the adapter of `github`, the tool
`pde-gh-write` files pull request writes under. It also writes
`hub-rules.json`, which names `~/.local/bin/hub` as the adapter of
`hub-rules`, the tool `hub rules add`, `change` and `end` file a
change to a hub's `rules.md` under. `hub auto approve` files the start
of an auto run under the same tool, with the action `start-auto-run`.
It writes `hub-goals.json`, which names `~/.local/bin/hub` as the
adapter of `hub-goals`, the tool `hub goals add` and `remove` file a
change to a project's goals under. And it writes `terms.json`, which
names `~/.local/bin/terms`, a link to the checkout's `ci/terms`, as
the adapter of `terms`, the tool an agent files a change to the
privacy scan's block or allow list under.

Each file has the same form. This complete file, saved as
`tracker.json`, registers the tool `tracker`:

```json
{
  "tool": "tracker",
  "program": "/usr/local/bin/tracker-tool",
  "args": ["approval-adapter"]
}
```

pdev then starts the adapter as
`/usr/local/bin/tracker-tool approval-adapter prepare`, and with `run`
in place of `prepare` for an approved request.
[Adapter program messages](requests.md#adapter-program-messages) lists
what the program reads and replies.

## Fields

| Field | Needed | Meaning |
|---|---|---|
| `tool` | yes | The tool's name, which a request must match letter for letter. It is also the tool's name in the run log and the source of the phone question; see [Names the phone accepts](#names-the-phone-accepts). |
| `program` | yes | The absolute path of the adapter program. `~` and `$HOME` are not expanded. |
| `args` | no | Arguments pdev passes before `prepare` or `run`, each as written, with no shell. |

pdev ignores any other field. The file's name can be anything that ends
in `.json`; only `tool` names the tool.

## Names the Phone Accepts

pdev sends `tool` to `moshi-hook` as the source of the phone question.
It sends the `tool` label of the request's card, when the card has one,
as the label the phone shows. `moshi-hook` refuses some names. pdev
checks only the first rule below, when it reads the registry files:

- The source must be 1 to 32 lowercase letters, digits, `.`, `_` or
  `-`, and start with a letter or digit.
- The source and the label must not be the name of an agent
  `moshi-hook` has built in, and the source must not be a name it keeps
  for its own commands.
- The label must not be longer than the label limit of `moshi-hook`,
  which its refusal prints.

A file whose `tool` breaks the first rule fails every lookup, as
[Rules](#rules) says, so no request is filed. A tool whose names break
another rule gets no phone question. The popup and the terminal still
work. A refused name is no decline: `moshi-hook
ask` exits 2 on such a usage error, and pdev reads only exit 0 as yes
and exit 1 as no. The request keeps waiting, and the refusal is saved
in the record's `moshi_error` field.

## Rules

pdev reads every file each time it looks a tool up, so a change takes
effect at the next request. A lookup fails, and no program starts,
when:

- No file names the tool.
- Two files name the tool. The error names both files, so you can
  remove one.
- `program` is not an absolute path. A relative path would start from
  the agent's request folder, so the agent could pick the program.
- `program` is missing, is a directory, or has no execute permission.
- Any file in the folder is not JSON, or cannot be read, even one for
  another tool. pdev cannot tell which tool a broken file names, so
  one broken file stops every tool's requests, pull request writes
  included.
- The `tool` of any file in the folder is not 1 to 32 lowercase
  letters, digits, `.`, `_` or `-`, starting with a letter or digit,
  even in a file for another tool. The error names the file.

## Who Writes the Files

pdev never writes these files, and a request never names its program.
The installer of a tool's adapter writes the tool's file, as
`pde-installer` does for `github`, `hub-rules`, `hub-goals` and `terms`,
or you write it by hand.

The code is in `internal/approval/registry.go`.
