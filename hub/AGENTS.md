# hub

Read this before you read or change `hub/`. For what a hub word
means, such as run folder or capability, read
[the hub dictionary](docs/reference/dictionary.md).

## Where code lives

A capability is one thing the hub does for the user. `src/` has one
folder for each of the nine that
[the dictionary](docs/reference/dictionary.md#capabilities) lists.

- A command file, `src/commands/<capability>/<command>.rs`, reads one
  command's flags and help, then calls the work. `hub park` is in
  `src/commands/sessions/park.rs`. To find a command's file, run
  `ls src/commands/*/park.rs`.
- A work file, `src/<capability>/<work file>.rs`, does the work.
- `src/shared/` holds what every capability uses, and
  `src/external/` the calls to outside programs such as Herdr.
- A folder's own rules, where it has any, are in the `//!` comment
  of its `mod.rs`.

Calls go one way. Command files call capability folders, which call
each other, `shared/` and `external/`. Only the programs, `src/main.rs`
and `src/bin/docs.rs`, call `commands/`, and `shared/` and `external/`
call no capability.

## Name a work file

Name a work file for what it does or keeps, such as
`sessions/closing.rs` for the work of `clean`, `park` and `stop`.
Its name is never a command's name and never ends with `_<command>`.
A folder that holds only one command's work, such as
`decisions/rules/`, may keep the command's name.

## Where tests go

Tests of one command or one source file sit under `tests/hub/`,
laid out as `src/` is, and build as one test binary.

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
  `tests/common/mod.rs` holds the doubles.
- A test of private code stays in its source file.
- The other files of `tests/`, such as `layers.rs` and
  `adapters.rs`, test no one command and stay where they are.

## Check a change

Run these in `hub/`:

| To | Run |
| --- | --- |
| Run the tests of one command, such as `hub park` | `cargo test park::` |
| Check which folder calls which, and work file names | `cargo test --test layers` |
| Check everything before a commit | `make check` |

`watch`, `board` and `auto` are also folder names, so
`cargo test watch::` runs the tests of the whole folder. For the
command alone, write the name twice, as in `cargo test watch::watch::`.

The pages for people are under `docs/`. Start at
[docs/README.md](docs/README.md).
