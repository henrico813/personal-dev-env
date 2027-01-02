---
name: nix-development
description: >-
  Plans, writes, refactors and reviews Nix code so that a reader new to
  Nix, such as a developer who knows another language, can follow it.
  It gives one layout for a NixOS module and for a package file, with
  named parts and a short last block that lists them in order. Use when
  planning changes to, changing or reviewing .nix files, such as NixOS
  modules, packages and flakes. Not for running Nix commands alone,
  such as a build or a deploy, and not for unrelated work in a
  repository that happens to contain Nix. The script a package builds
  belongs to its own language's skill, such as python-development.
metadata:
  scope: personal
---

# Nix Development

Nix is hard to read for someone who knows another language. A Nix
file does not run from top to bottom, its blocks have no names, and
nothing in it says what happens on the machine or in which order.
This skill gives one layout that answers those questions. Follow it
for each Nix file you add, and for each one a task asks you to make
readable. Repository instructions and the repository's own layout win
where they differ.

## Inputs

- The Nix files to plan, write or review.
- The repository's check command, such as `nix flake check`, and its
  formatter when it has one.
- For a review, the diff and the commit it starts from.

## Know the two times

Explain the code to yourself in these terms before you write or
review it. The header comment of each file says the same in its own
words.

- Build time: Nix reads every file, calls its functions and writes
  files into the Nix store. Nothing here changes later, and the order
  of the blocks in a file has no effect.
- Run time: the machine uses those files. systemd starts the units a
  module described, and a command a package built runs.
- A Nix file holds no state. State means data that changes while
  the machine runs, such as a file that records the last run. A Nix
  file can name that file's path, but the path is a setting, fixed
  at build time like every other value in the file. Only the programs
  on the machine read and write what the file holds.

[references/nix-terms.md](references/nix-terms.md) explains the Nix
words used below, such as `let`, attribute set and `callPackage`.
Read it when a word here is new to you, and use its wording when you
explain one in a comment.

## Lay out a file

A module and a package file take the same layout. A complete module
is in [examples/backup-check.nix](examples/backup-check.nix), and its
package in
[examples/packages/backup-check/default.nix](examples/packages/backup-check/default.nix).
Read both before you write a file in this layout.

1. Open with a header comment. Its first sentence says what the file
   does for the machine's owner, such as "Runs a daily check of the
   backup folder."
2. After a blank comment line, tell the reader where to start: the
   last block, after `in`. Nix requires the definitions to come
   first, so the block a reader needs first is at the end.
3. List the steps after that sentence, numbered, in the order the
   machine uses them at run time. For a package, list the steps of its
   build. Each step is one plain sentence under 80 characters.

   ```nix
   # Runs a daily check of the backup folder.
   #
   # Read the block after `in` at the end first. It lists the parts
   # in the order the host uses them:
   #
   # 1. Create the state folder at boot.
   # 2. Start the check each day at 03:45.
   # 3. Run the checker, which reports failures.
   ```

4. Define each part under a name in one `let` block. A part is one
   thing a step makes, such as a systemd unit. Put the parts in the
   order of the steps. Name a part for what it does at run time, verb
   first, in words that match its step.

   ```nix
   # A systemd-tmpfiles line: d makes a folder with this mode, owner
   # and group, and - means it is never cleaned up.
   createStateFolder = "d ${fixedPaths.folder} 0700 root root -";
   startCheckDaily = { ... };
   runChecker = { ... };
   ```

   What the parts use comes before them in the same `let` block, in
   this order: the settings, the packages, then the functions. These
   are values, not steps, so name the settings and packages with
   nouns, such as `checker`. A function is the one value named verb
   first, as "Write a function only for a real difference" says,
   since calling it makes something.

   To tell a part from a value, look at the last block, which step 5
   describes. It places each part in an option or a build phase.
   Besides the parts, it holds only `hostSettings` and a package's
   plain facts. Any other value stays in the `let` block. So a build
   result that only a later part uses, such as an unpacked archive,
   is a value. Name it with a noun, such as `unpackedApp`. Give it no
   header step of its own; the step of the part that uses it may say
   how it is made.

5. End with a short block that only assigns each name to its place,
   in the order of the steps. This block is the file's table of
   contents. A module with options assigns `hostSettings` first,
   then puts the parts under `config`. A package's last block also
   holds its plain facts, such as `pname`, `version`, `src`, `meta`,
   its build inputs and its build flags, such as `doCheck`. A step's
   result is a part. A plain fact or the options set is not, so the
   header lists no step for it.

   ```nix
   in
   {
     options.services.backupCheck = hostSettings;

     config = lib.mkIf settings.enable {
       systemd.tmpfiles.rules = [ createStateFolder ];
       systemd.timers.backup-check = startCheckDaily;
       systemd.services.backup-check = runChecker;
     };
   }
   ```

   Give each part one option path when you can. When one step sets
   options under several paths, such as a desktop session that sets
   both `services.xserver` and `environment.systemPackages`, its part
   may hold all of them. Then list the parts in `lib.mkMerge` under
   `config`, in step order, and explain `mkMerge` there. With an
   enable option, `lib.mkIf` goes outside and wraps the merge:

   ```nix
   # mkMerge joins several sets of options into one.
   config = lib.mkIf settings.enable (
     lib.mkMerge [ startDesktop installApps ]
   );
   ```

6. Write no comment that numbers or restates a step above a part,
   such as `# Step 2. Start the timer.` The header's list and the
   names already say it, and a second copy goes stale.

A file with one part, such as a package that only wraps one script,
needs only the header's first sentence. Do not split it into names to
follow the layout. A wrapper whose `let` block holds only values for
its one call, such as its flags, is such a file. The example package
is not: its last block places two named build phases, so it has two
parts.

## Name the settings

A reader must see at once which values a machine chooses and which
are fixed.

- Give a module the values that differ between machines as options,
  such as an address. Define them under the name `hostSettings`, with
  one comment line above that says who provides them. Each option
  has a type and a description.

  ```nix
  # The host provides the following settings for the backup check.
  hostSettings = {
    enable = lib.mkEnableOption "the daily backup check";
    reportUrl = lib.mkOption {
      type = lib.types.str;
      description = "URL that receives each failure.";
    };
  };
  ```

- Right after `hostSettings`, read the values the host gave through
  one name: `settings = config.services.backupCheck;`. Parts then
  use `settings.reportUrl`. `hostSettings` declares the options, and
  `settings` holds what the host set them to.
- A module that no host configures has no options, no
  `hostSettings` and no `settings`.
- Keep the values the file fixes in one named set. Name it
  `fixedPaths` when it holds only folders and files. When it also
  holds one other value, such as a user name or a screen size, name
  the whole set `fixedSettings`. A reader then finds every fixed value
  in one place. A file with no fixed values needs no such set.
- Never name a set of settings `state` or `interface`. Both words
  mean something else in other languages, and neither set changes
  after the build. Keep the word state for the files a program
  changes at run time.
- Add an option only for a value some machine sets. An option nothing
  sets is one more thing to read.

## Write a function only for a real difference

Write a Nix function when two parts differ only by their inputs, such
as two timers with different times. Name it verb first, and give it
named arguments.

```nix
startDaily = { at, unit }: {
  wantedBy = [ "timers.target" ];
  timerConfig = { OnCalendar = "*-*-* ${at}"; Unit = unit; };
};
```

A part used once stays a plain value. A function with one caller
makes the reader jump for nothing.

## Keep logic out of Nix

A Nix file declares three things: what exists, when it runs and with
which settings. Code that runs commands one after another, tests a
condition or loops goes into a script that a package installs.

- Put each script in its own file beside the package's `default.nix`,
  not in a string inside a Nix file. A linter and tests can then
  read it, and its language's skill applies to it.
- A shell string may stay in Nix when it holds at most five
  commands, with no condition, loop or temporary folder, so a reader
  sees all of it at once. A command counts once however many lines
  its arguments fill, and `runHook` lines do not count. This covers a
  build phase, such as the lines that install a file, and a shell
  hook a module sets, such as a unit's `script` or `preStart`. Move a
  longer string to a script.
- Config text for another program, such as an X server section, is
  data, not a script. Keep it in a string while it fits in 20 lines,
  and move a longer one to its own file beside the module, since a
  long string hides the parts around it.
- Keep each package in its own folder under the repository's
  packages folder, such as `packages/backup-check`, apart from the
  modules that use them. A module calls it with `pkgs.callPackage`
  and that folder's path, gives it only its settings, and wires the
  result into the machine.
- Run a script's tests in the package's build, so a failing test
  stops the build before a deploy.
- Pass settings from Nix to a script in one visible place, such as
  the wrapper's variables or one settings file.
- When a file Nix does not build, such as a compose file, must hold
  a value the Nix file also holds, write a comment at each copy that
  names the other file. Nothing else keeps the two copies the same.

  ```nix
  # Must match the volume in compose.yaml.
  folder = "/var/lib/backup-check";
  ```

## Comment for a reader new to Nix

Follow the `self-documenting-code` skill. These rules add to it.

- Explain a Nix function, keyword or option the first time a file
  uses it, in one or two sentences, when a reader of another language
  would not guess what it does from its name. `callPackage`, `rec`,
  `mkIf` and `mkMerge` need this; `systemd.services` and
  `mkEnableOption` do not.

  ```nix
  # callPackage calls the function in the package's default.nix. It
  # fills in programs such as python3 by name, and these settings.
  checker = pkgs.callPackage ./packages/backup-check { ... };
  ```

- Say why a value is what it is when the reason is not in the code,
  such as why state is kept on another disk.
- A package function's arguments come from two places: `callPackage`
  fills in some, and the caller gives the rest. Put the two kinds
  apart in the argument list, with one comment line above each that
  says where they come from. When all of them come from
  `callPackage`, one comment line above the list says so.

## Check that a refactor changed nothing

A change to layout, names or comments must build the same system.
Nix can prove it.

1. Before the change, print the derivation path of what the file
   builds. The derivation path is the Nix store path of the build
   recipe, and it changes when any input of the build changes. For a
   NixOS host in a flake, where `<flake>` is the folder that holds
   `flake.nix` and `<host>` is the host's name in it:

   ```bash
   nix eval --no-write-lock-file --raw \
     <flake>#nixosConfigurations.<host>.config.system.build.toplevel.drvPath
   ```

   In a Git checkout with no `flake.lock`, Nix writes one and adds
   it to Git's index, which leaves the checkout changed.
   `--no-write-lock-file` stops that, so a review stays read-only.

2. Make the change and print the path again. The same path means the
   built system is the same, byte for byte.
3. A package whose `src` is its own folder gets a new path when any
   file in the folder changes, its `default.nix` and comments
   included. The host's path then changes too, and that alone is not
   a finding. Compare the package's phases instead. Print them before
   and after, and compare the two outputs:

   In a flake repository, run this from its top folder:

   ```bash
   nix eval --impure --json --expr '
     let
       flake = builtins.getFlake (toString ./.);
       pkgs = import flake.inputs.nixpkgs {
         system = builtins.currentSystem;
       };
     in
     pkgs.callPackage ./packages/backup-check {
       reportUrl = "http://192.0.2.10/";
       lastRunFile = "/run/last-run.json";
     }' --apply 'p: { inherit (p) checkPhase installPhase; }'
   ```

   Use the package's folder and the settings its module passes; any
   values do, as long as both runs use the same ones. `--impure` lets
   the expression read the checkout's folder and the current system,
   which a pure evaluation does not allow.
4. Run the repository's check command and its formatter.

Report which of these you ran. A different path after a change you
meant to be a refactor is a finding, not a detail.

## Review a Nix change

Load `review-plan` for the review itself, and report in its
layout. For each Nix file in the change, read it as a developer who
knows another language and has never seen Nix. Report each hard part
as one finding, as Output format says. A hard part is a place where
that reader cannot tell one of these:

- what the file does on the machine, and in which order
- which block to read first
- what a part is for, because it has no name or a name that does not
  say
- which values a machine sets and which are fixed
- what a Nix function or keyword does, when no comment explains it
- where logic runs, because a Nix string holds more than "Keep logic
  out of Nix" allows

## Output format

In a review, each hard part is one finding under `review-plan`'s
required corrections. A better name or comment for a part the reader
can already follow goes under its optional suggestions. A finding
keeps `review-plan`'s line. Its problem says what the reader cannot
tell, and its reason gives the fix with its new name or comment text:

```text
- <what the reader cannot tell> - <the fix> - <file>:<line>
```

Also say which checks you ran from "Check that a refactor changed
nothing", or that the change is not a refactor, such as one that adds
files or behavior.

## Guardrails

- Never change what a file builds while changing its layout. Do a
  layout change and a behavior change as separate commits.
- Never reorder parts to change behavior. Order in a Nix file has no
  effect; a unit's `after` and `requires` set the order at run time.
- Keep each detail of a real machine out of examples and comments,
  such as its name, an address, a PCI bus ID or the path of its data
  folder. Use made-up values, such as `192.0.2.10`. The privacy
  review in the `pull-request` skill says what else counts.

## When a tool is missing

- If `nix` is not installed, say that no check ran. Check brackets and
  semicolons by reading, and mark the change as unbuilt.
- If the repository has no check command, run `nix-instantiate
  --parse <file>` on each changed file, which finds syntax errors
  only.

## Final checks

- Each file's header says what it does and lists its steps in run
  order, each step one sentence under 80 characters.
- Each part has a name that matches its step, and the last block
  lists the names in the same order.
- No comment numbers or restates a step above a part.
- Host settings are options under `hostSettings`; fixed values are in
  one named set; no set is named `state` or `interface`.
- No Nix string holds a script, apart from a build phase or shell
  hook of at most five commands. Config text in a string fits in 20
  lines.
- A refactor's derivation path, or its phases, are the same before
  and after, and your report says which you compared.

## References

- [references/nix-terms.md](references/nix-terms.md): read when a Nix
  word is new to you, or before you explain one in a comment.
- [references/evaluation.md](references/evaluation.md): read only
  when testing or revising this skill.

## Remembering corrections

When the user corrects how you plan, write or review Nix code,
follow [skill-fix](../skill-fix/SKILL.md) with the skill name
`nix-development`, and offer once to fix the skill's text.
