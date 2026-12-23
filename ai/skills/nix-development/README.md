# Nix Development Skill

This bundle gives one layout for Nix code that a reader new to Nix
can follow. `SKILL.md` defines when and how agents use it.

## Compatibility

The examples use the NixOS module system and Nixpkgs functions that
have been stable for years: `mkOption`, `mkEnableOption`, `mkIf`,
`callPackage`, `stdenvNoCC.mkDerivation` and `makeWrapper`. The
glossary also covers `writeShellApplication`. Check the repository's
pinned Nixpkgs in `flake.lock` before you use a newer function.

## Sources

`references/nix-terms.md` sums up these manuals in its own words:

- The Nix Reference Manual, on the language: attribute sets, `let`,
  functions, `rec`, `inherit`, strings, paths and lazy evaluation.
  <https://nix.dev/manual/nix/latest/language/>
- The Nixpkgs Reference Manual, on `mkDerivation` and its phases,
  `callPackage`, `makeWrapper` and `writeShellApplication`.
  <https://nixos.org/manual/nixpkgs/stable/>
- The NixOS Manual, on writing modules: `options`, `config`,
  `mkOption`, `mkEnableOption`, `mkIf` and `imports`.
  <https://nixos.org/manual/nixos/stable/#sec-writing-modules>

The layout itself, named parts with a last block that lists them in
run order, is this skill's own rule and comes from none of them.
Usual NixOS style writes each block in place.

## Maintenance

Build the example module after changing a file under `examples/`, as
`examples/README.md` says.
