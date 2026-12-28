# Nix development examples

These files show the layout the skill describes. Read them as
reference; do not copy them as a starter project.

- `backup-check.nix`: a NixOS module with host settings, fixed
  paths, one function and five named parts.
- `packages/backup-check/default.nix`: the package the module calls.
- `packages/backup-check/backup_check.py` and its test: the script
  the package builds, so the example builds whole.

`check.nix` checks them. Run this from this folder, with the path of
a Nixpkgs checkout:

```bash
nix-build --no-out-link check.nix --arg nixpkgs <path>
```

It evaluates the module, builds the package and runs the package's
test. It prints a store path when all three worked.
