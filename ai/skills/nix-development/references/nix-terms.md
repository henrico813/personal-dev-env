# Nix terms for a reader of another language

Each entry says what the word means in terms a developer who knows
another language already has. The wording sums up the Nix manual,
the Nixpkgs manual and the NixOS manual, which `README.md` lists.

## Contents

- [The language](#the-language)
- [Packages](#packages)
- [NixOS modules](#nixos-modules)
- [systemd words in a module](#systemd-words-in-a-module)

## The language

- Attribute set: a record of names and values, written
  `{ name = value; }`. Other languages call it a dictionary or an
  object. Most of a Nix file is one.
- `a.b.c = value;`: a short way to write nested sets. It is the same
  as `a = { b = { c = value; }; };`.
- `let ... in`: local names. The definitions sit between `let` and
  `in`, and the expression after `in` is the result. Definitions may
  come in any order and may use each other.
- Function: written `argument: result`. `{ a, b }: result` takes one
  attribute set and names its fields. `...` in that list allows
  fields the function does not name.
- Calling a function: write the function, a space and the argument,
  as in `startDaily { at = "03:45:00"; }`. There are no parentheses
  or commas.
- `rec { ... }`: a set whose fields may use each other, such as a
  file path built from a folder in the same set.
- `inherit name;`: short for `name = name;`. `inherit (set) name;` is
  short for `name = set.name;`.
- `"${value}"`: puts a value into a string. A package put into a
  string becomes its path in the Nix store.
- `'' ... ''`: a string over several lines. Nix removes the shared
  indent. `${...}` still works inside it.
- Path: a value such as `./file` or `../folder`, written with no
  quotes. When a path is used in a build, Nix copies the file or
  folder into the Nix store first.
- Lazy: Nix works out a value only when something uses it. This is
  why a name may be used above the line that defines it.
- `import ./file.nix`: loads a Nix file and gives its value, often a
  function that the caller then calls.

## Packages

- Derivation: a build recipe. It names the inputs, the commands and
  the output folder. Building it gives a read-only folder in the Nix
  store.
- Nix store: the folder `/nix/store`, which holds every built
  package under a name that starts with a hash of its inputs. Two
  builds from the same inputs get the same path, which is what makes
  the derivation path a test of "nothing changed".
- Derivation path: the store path of the recipe itself, which ends
  in `.drv`. It is not the output path, the folder the build fills.
  It changes when any input changes, even a comment in a source file.
- `pkgs`: the set of every package in Nixpkgs, such as `pkgs.curl`.
  `lib` is its set of helper functions, such as `lib.makeBinPath`,
  which turns a list of packages into a `PATH` string.
- `pname` and `version`: the package's name and version. Nix joins
  them into the name of the store folder.
- `nativeBuildInputs`: programs the build itself runs, such as
  `makeWrapper`. `nativeCheckInputs` are programs only the tests
  run, such as `pytest`.
- `doCheck = true`: run `checkPhase`. `dontBuild = true`: skip the
  compile phase, for a package with nothing to compile.
- `runHook preInstall` and `runHook postInstall`: run any extra
  commands another part of Nixpkgs attached before and after the
  install phase. A phase you write keeps both lines so those commands
  still run. Each phase has its own pair, such as `preCheck` and
  `postCheck`.
- `mkDerivation`: the Nixpkgs function that makes a derivation. It
  runs phases in a fixed order, such as `checkPhase` for tests and
  `installPhase` to fill the output folder, `$out`.
- `stdenvNoCC`: the build environment with no C compiler, for a
  package with nothing to compile. `stdenvNoCC.mkDerivation` makes a
  derivation in it.
- `callPackage`: calls the function in a package file. It fills each
  argument that is the name of a package in Nixpkgs, such as
  `python3`, and takes the rest from the set the caller gives.
- `writeShellApplication`: makes a command from a shell script. It
  puts the programs in `runtimeInputs` on `PATH`, turns on the
  shell's strict options and runs ShellCheck on the script at build
  time.
- `makeWrapper`: makes a small command that sets variables or `PATH`
  and then starts another program.

## NixOS modules

- Module: a file that gives a function from `{ config, lib, pkgs,
  ... }` to an attribute set. NixOS merges the sets of every module
  into one configuration and builds the system from it.
- `options`: the settings a module declares, each with a type and a
  description. Another file gives them values.
- `config`: the values a module sets, such as systemd units. A
  module with no `options` may leave the word out and give the
  values directly. The `config` argument of the module function is a
  different thing: it holds the merged values of every module, so
  `config.services.backupCheck` reads what the host set.
- `mkOption`, `mkEnableOption`: declare one option. `mkEnableOption`
  declares a yes or no option that is off by default.
- `mkIf condition { ... }`: sets the values only when the condition
  holds, such as when the host turned the module on.
- `mkMerge [ a b ]`: joins several sets of options into one, as if
  one block had set them all.
- `imports`: the list of other module files a module pulls in.
- Flake: a repository's `flake.nix`, which names its inputs, such as
  Nixpkgs, and its outputs, such as one NixOS configuration per host.
  `flake.lock` pins each input to one commit.

## systemd words in a module

These come from systemd, not Nix. `man systemd.unit`,
`man systemd.service` and `man systemd.timer` explain the rest.

- `wantedBy`: starts the unit along with the named target, such as
  `timers.target` for every timer at boot.
- `after` and `requires`: set the order of units at run time. The
  order of blocks in a Nix file never does.
- `Type = "oneshot"`: the service runs one command and ends, like a
  script, with no process left running.
- `Persistent = true`: a timer that was missed while the machine was
  off fires at the next boot.
- `OnCalendar`: when a timer fires, such as `*-*-* 03:45:00` for
  each day at 03:45.
