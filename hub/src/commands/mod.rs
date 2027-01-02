//! Holds one folder per capability. Each folder holds one file per
//! hub command. A command file reads its command's flags, calls the
//! work in its capability's folder and returns an `Outcome` or a
//! `HubError`, so tests read plain values. `cli.rs` and
//! `invocation.rs` are not command files. `cli.rs` reads the command
//! line, and clap prints usage and errors there. `invocation.rs`
//! holds what one command gets from outside the program.
//!
//! Read `run` first. It matches every command and calls its file.

pub mod auto;
pub mod board;
pub mod cli;
pub mod decisions;
pub mod history;
pub mod invocation;
pub mod layout;
pub mod messages;
pub mod presence;
pub mod sessions;
pub mod watch;

use std::path::Path;

use crate::commands::cli::{Cli, Command};
use crate::commands::invocation::Invocation;
use crate::shared::run_folder::RunFolder;
use crate::shared::{HubError, Outcome};

/// Checks `--machine` and runs the command. A command finds its run
/// folder before it reads anything else, so a missing folder is
/// reported first.
pub fn run(cli: &Cli, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    if cli.machine.is_some() && !cli::can_take_machine(&cli.command) {
        let name = cli.command.name();
        return Err(HubError::Usage(format!(
            "{name} works on this machine only"
        )));
    }
    match &cli.command {
        Command::Status(args) => sessions::status::run(args, invocation),
        Command::Next(args) => watch::next::run(args, invocation),
        Command::Watch(args) => watch::watch::run(args, invocation),
        Command::Send(args) => messages::send::run(args, cli.machine.as_deref(), invocation),
        Command::Inbox(args) => messages::inbox::run(args, invocation),
        Command::At(args) => messages::at::run(args, invocation),
        Command::Wait(args) => watch::wait::run(args, invocation),
        Command::Read(args) => messages::read::run(args, invocation),
        Command::Report(args) => messages::report::run(args, invocation),
        Command::Note(args) => messages::note::run(args, invocation),
        Command::Brief(args) => decisions::brief::run(args, invocation),
        // Every hub on this PC shares the question numbers, so `--run` goes unread.
        Command::Waiting(args) => decisions::waiting::run(args, invocation),
        Command::Rules(args) => decisions::rules::run(args, invocation),
        Command::Approval(args) => decisions::approval::run(args, invocation),
        Command::Ask(args) => decisions::ask::run(args, invocation),
        Command::Answer(args) => decisions::answer::run(args, invocation),
        Command::Picks(args) => decisions::picks::run(args, invocation),
        Command::Groom(args) => decisions::groom::run(args, invocation),
        Command::Goals(args) => decisions::goals::run(args, invocation),
        Command::Artifacts(args) => decisions::artifacts::run(args, invocation),
        Command::Away(args) => presence::away::run(args, invocation),
        Command::Back(args) => presence::back::run(args, invocation),
        Command::Handoff(args) => sessions::handoff::run(args, invocation),
        Command::Start(args) => sessions::start::run(args, invocation),
        Command::Launch(args) => sessions::launch::run(args, invocation),
        Command::Adopt(args) => sessions::adopt::run(args, invocation),
        Command::Clean(args) => sessions::clean::run(args, invocation),
        Command::Park(args) => sessions::park::run(args, invocation),
        Command::Stop(args) => sessions::stop::run(args, invocation),
        Command::Auto(args) => auto::auto::run(args, invocation),
        Command::Flag(args) => layout::flag::run(args, cli.machine.as_deref(), invocation),
        Command::Unflag(args) => layout::unflag::run(args, cli.machine.as_deref(), invocation),
        Command::Typed(args) => history::typed::run(args, invocation),
        Command::Week(args) => history::week::run(args, invocation),
        Command::Transcript(args) => history::transcript::run(args, invocation),
        Command::Usage(args) => history::usage::run(args, invocation),
        Command::Timeline(args) => history::timeline::run(args, invocation),
        Command::Alive(args) => sessions::alive::run(args, invocation),
        Command::Requests(args) => decisions::requests::run(args, invocation),
        Command::Go(args) => layout::go::run(args, invocation),
        Command::Gather(args) => layout::gather::run(args, invocation),
        Command::Desk(args) => layout::desk::run(args, invocation),
        Command::Restore(args) => layout::restore::run(args, invocation),
        Command::Board(args) => board::board::run(args, cli, invocation),
    }
}

/// Starts a dead watch again for the run, after `run_report` or
/// `run_wait` saves its work. A program path that cannot be read
/// only skips the restart, since that work is already saved.
pub(crate) fn restart_watch(
    invocation: &Invocation<'_>,
    run: &RunFolder,
    state_folder: &Path,
) -> Option<String> {
    let program = invocation.this_program.as_ref().ok()?;
    crate::watch::restart_stopped_watch(run, state_folder, program)
}
