# Adapter Registry Files

An adapter prepares and makes the changes to one tool, such as an issue
tracker. The registry tells pdev which program is the adapter of each
tool. It is the `*.json` files in
`~/.config/pde/approval-adapters.d/`, or in
`$XDG_CONFIG_HOME/pde/approval-adapters.d/` when that variable is set.

Each file registers one tool, and no tool has an adapter without a
file. `pde-installer install full` writes `github.json`, which names
`~/.local/bin/pde-gh` as the adapter of `github`, the tool
`pde-gh-write` files pull request writes under.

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
| `tool` | yes | The tool's name, which a request must match letter for letter. It is also the tool's name in the run log. |
| `program` | yes | The absolute path of the adapter program. `~` and `$HOME` are not expanded. |
| `args` | no | Arguments pdev passes before `prepare` or `run`, each as written, with no shell. |

pdev ignores any other field. The file's name can be anything that ends
in `.json`; only `tool` names the tool.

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

## Who Writes the Files

pdev never writes these files, and a request never names its program.
The installer of a tool's adapter writes the tool's file, as
`pde-installer` does for `github`, or you write it by hand.

The code is in `internal/approval/registry.go`.
