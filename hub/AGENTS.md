# hub

This is the one rules file for working on `hub/` code, tests and
docs. Read it before you read or change `hub/`. No subfolder has its
own `AGENTS.md`; a folder's own rules, where it has any, live in
the `//!` comment of its `mod.rs`. For what a hub word means, such
as run folder or capability, read
[the hub dictionary](docs/reference/dictionary.md).

## Which skill to load

Load the `hub-map`, `hub-change` or `hub-organize` skill as its
description says. They live in `.agents/skills/` at the top of this
repository, and the routing lines in the top `AGENTS.md` say when to
load each one.

## Where code lives

A capability is one thing the hub does for the user. `src/` has one
folder for each of the nine that
[the dictionary](docs/reference/dictionary.md#capabilities) lists.

- A command file, `src/commands/<capability>/<command>.rs`, defines
  one command's clap flags and each flag's help. It gets an
  `Invocation` and calls its capability work with plain values from
  it, never passing `Invocation` down a layer. It may also hold small
  helpers that read the command's own values or paths, such as
  `parse_since` in `src/commands/history/typed.rs`. All other work
  goes in the capability folder. `hub park` is in
  `src/commands/sessions/park.rs`. To find a command file, read
  `docs/reference/repomap.md` or run `ls src/commands/*/park.rs`.
- `src/commands/cli.rs` holds each command's help text (`///`
  comments on `Command` variants) and the hand-written `hub --help`
  list in `help_template`. `src/commands/` also holds
  `invocation.rs` and `mod.rs`.
- A work file, `src/<capability>/<work file>.rs`, does the work.
- `src/shared/` holds what every capability uses: `HubError`,
  `Tools`, `Outcome`, run folder paths, events and parked records.
- `src/external/` holds the calls to outside programs that several
  capabilities share, such as Herdr, git, GitHub, `card`, processes
  and agent programs. A call that only one capability makes stays in
  that capability, as `src/external/mod.rs` says.
- `src/reference/` and `src/bin/docs.rs` build and write the
  generated reference pages for `make docs`.
- A folder's own rules, where it has any, are in the `//!` comment
  of its `mod.rs`.

Calls go one way. Command files call capability folders, which call
each other, `shared/` and `external/`. Only the programs, `src/main.rs`
and `src/bin/docs.rs`, call `commands/`, and `shared/` and `external/`
call no capability.
`shared/` and `external/` call no `crate::reference` either.

`tests/layers.rs` checks these rules. On a failure, follow its
message, and never add an exception to `tests/layers.rs`, since it is
the only check of the layers:

- When code outside `commands/`, `src/main.rs` and `src/bin/docs.rs`
  uses an item of `crate::commands`, move that item out of
  `commands/` into the capability or `shared/` layer it belongs to.
- When `shared/` or `external/` names a capability, move the code
  that names it out. When one capability uses that code, move it
  there. When several do, move it into the capability it names; the
  others call it there, since capabilities may call each other.
- When a work file has a command's name, rename the work file.

## Add a command or capability

To wire a new command under an existing capability:

1. Create `src/commands/<capability>/<command>.rs` for its clap
   flags, flag help and `run` entry point, and add
   `pub mod <command>;` to `src/commands/<capability>/mod.rs`.
2. In `src/commands/cli.rs`, add the `Command` variant with its
   `///` command help text, its arm in `Command::name` and
   `can_take_machine`, and its line in `help_template`. That line
   puts `*` after the name when the command takes `--run`.
3. In `src/commands/mod.rs`, add the dispatch arm in
   `commands::run`.
4. Place the work in `src/<capability>/` and its behavior tests in
   `tests/hub/commands/<capability>/<command>.rs`.
5. After the command's first `///` paragraphs in `src/commands/cli.rs`,
   list what it prints and its exit codes, one paragraph per line or
   case.
6. Run `make docs`, then `make check`, and commit the pages that
   `make docs` rewrites.

Add a new capability folder only when the work fits none of the nine
and the user approves it. Adding one also needs `pub mod` in
`src/lib.rs` and `src/commands/mod.rs`, folders under `src/`,
`src/commands/` and `tests/hub/`, and updates to this file and
`docs/reference/dictionary.md`.

## Name a work file and summarize each file

Name a work file for what it does or keeps, such as
`sessions/closing.rs` for the work of `clean`, `park` and `stop`.
Its name is never a command's name and never ends with `_<command>`.
This keeps `cargo test <capability>::<command>::` to one command's
tests. A folder that holds only one command's work, such as
`decisions/rules/`, may keep the command's name. `tests/layers.rs`
checks this rule.

Start every `.rs` file under `src/` with a `//!` comment whose first
sentence fits in 60 characters (counted in characters, not bytes;
periods inside backticks do not end the sentence). `make docs` reads
that first sentence into `docs/reference/repomap.md`, and
`tests/drift/repomap.rs` fails `make check` when a file lacks a
summary or exceeds 60 characters.

## Where tests go

`docs/reference/repomap.md` leaves out `tests/` because its layout
changes rarely. Tests of one command or one source file sit under
`tests/hub/`, laid out as `src/` is, rooted at `tests/hub/main.rs`,
and build as one test binary. For hub code, these rules win over
the `rust-development` skill's advice to keep tests beside the code:

- A test goes with the function its name starts with. When a command
  file calls that function, such as `run_park`, the test goes in
  `tests/hub/commands/<capability>/<command>.rs`.
- Otherwise the test goes at the path of the file that defines the
  function, such as `tests/hub/watch/mod.rs` for `check_once`.
- A test that runs the built program goes with the command it runs.
  One that no one command owns, such as the exit code table, goes in
  `tests/hub/commands/cli.rs`.
- A new test file needs a `mod` line in the `mod.rs` beside it.
- A helper that one test file uses stays in that file. One that
  several files of one folder use goes in that folder's `mod.rs`.
  `tests/common/mod.rs` holds shared helpers and doubles.
- A test of private code stays in its source file.

Top-level test targets and fixtures stay under `tests/`:

- `tests/layers.rs` checks layer boundaries and work file names.
- `tests/drift/` (`help_pages.rs`, `repomap.rs`, `help_list.rs`, rooted
  at `tests/drift/main.rs`) holds drift tests. `make test` skips it;
  `make check` runs it with `cargo test --test drift`.
- `tests/adapters.rs` tests the calls in `src/external/`, and
  `tests/live_herdr.rs` holds opt-in tests against a real Herdr.
- `tests/pi_sessions.rs` tests reading Pi's session files, and
  `tests/version.rs` tests the version text the build script makes.
- `tests/samples/` holds sample files that tests read.

## Where docs live

`docs/reference/repomap.md` also leaves out `docs/`. Start at
[docs/README.md](docs/README.md), which points to each doc type:

- Generated reference pages (written by `make docs`, kept in Git,
  never edited by hand): `docs/reference/short-help.md`, every
  command's `-h`; `docs/reference/full-help.md`, every command's
  `--help`; and `docs/reference/repomap.md`. When a command's output
  or exit codes change, update its help in `src/commands/cli.rs`.
- Hand-written reference page: `docs/reference/dictionary.md`.
- Guides and narratives: `docs/tutorials/`, `docs/how-to/` and
  `docs/explanation/`.

## Check a change

Run these in `hub/`:

| To | Run |
| --- | --- |
| Run the tests of one command, such as `hub park` | `cargo test sessions::park::` |
| Check layer boundaries and work file names | `cargo test --test layers` |
| Rewrite the generated reference pages | `make docs` |
| Run unit, behavior and layer tests (skips drift) | `make test` |
| Check format, clippy, all tests and drift (matches CI) | `make check` |
| Inspect Rust type APIs (no screen; `--open` only at a screen) | `cargo doc --no-deps` |

`cargo test` runs each test whose path holds the filter, so a filter
of the command name alone can catch other tests. `flag::` also runs
the `unflag` tests, and `watch::` runs the whole `watch` folder. Put
the capability first, as in `cargo test <capability>::<command>::`,
such as `cargo test layout::flag::`.

When `make` is missing, run the commands that `Makefile` lists under
the target, one at a time. When `cargo` is missing, stop and report
it, since no check can run without it.

Fix each drift failure at its source:

- On a `tests/drift/help_pages.rs` or `tests/drift/repomap.rs` page
  drift failure, run `make docs` and commit the updated pages.
- On a `tests/drift/help_list.rs` failure, edit that command's line
  in `help_template` in `src/commands/cli.rs`. The line must match
  the command's first `///` help line, and put `*` after the name
  when the command takes `--run`. `make docs` does not edit `cli.rs`.
- On a `tests/drift/repomap.rs` summary failure, write a `//!`
  summary if missing, or shorten the file's first `//!` sentence to
  at most 60 characters, then rerun `make docs` and `make check`.
