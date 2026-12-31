//! Runs one hub command and exits with its code. It reads the
//! environment and the clock into an `Invocation`, so tests pass in
//! every value instead. Read `commands::run` to see every command in
//! one place.

use std::env;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use hub::commands;
use hub::commands::cli::{self, Cli};
use hub::commands::invocation::Invocation;
use hub::external::cards::CardCli;
use hub::external::github::GhCli;
use hub::external::groomer::OpenCodeGroomer;
use hub::external::herdr::HerdrCli;
use hub::external::programs::{self, opencode::OpenCodeProgram, pi::PiProgram};
use hub::external::requests::RequestFolder;
use hub::shared::Outcome;
use hub::shared::parked_records::ParkedFolder;
use hub::shared::{HubError, OwnedTools, RouteScript};
use jiff::Zoned;

/// The wait between reads of a reopened agent's session ID.
const REOPEN_POLL: Duration = Duration::from_secs(1);

/// Parses the command line, runs the command, prints its lines or its
/// error, and returns its exit code.
fn main() -> ExitCode {
    match cli::parse_command().and_then(|cli| run_command(&cli)) {
        Ok(outcome) => print_lines(&outcome.lines),
        Err(error) => {
            eprintln!("hub: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

/// Builds the outside systems and the `Invocation`, then runs the
/// command.
fn run_command(cli: &Cli) -> Result<Outcome, HubError> {
    let owned_tools = read_owned_tools(cli);
    commands::run(cli, &read_invocation(&owned_tools))
}

/// Prints each line on standard output and returns success. A reader
/// that closes early, as `head` does, ends the printing with no error.
/// Any other write failure prints its reason and returns 1.
fn print_lines(lines: &[String]) -> ExitCode {
    use std::io::{ErrorKind, Write};

    let mut stdout = std::io::stdout().lock();
    for line in lines {
        match writeln!(stdout, "{line}") {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::BrokenPipe => break,
            Err(error) => {
                eprintln!("hub: cannot write output: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

/// Builds the outside systems from `HOME`, `HERDR_PANE_ID` and the
/// program variables.
fn read_owned_tools(cli: &Cli) -> OwnedTools {
    let home = read_home();
    let local_state = home.join(".local/state");
    let state_folder = local_state.join("pde");
    OwnedTools {
        herdr: HerdrCli::new(
            PathBuf::from("herdr"),
            cli.machine.clone(),
            find_socket(&home),
        ),
        cards: CardCli::new(PathBuf::from("card")),
        pull_requests: GhCli::new(PathBuf::from("gh")),
        groomer: OpenCodeGroomer::new(PathBuf::from("opencode"), state_folder.join("hub")),
        opencode: OpenCodeProgram::from_home(&home),
        pi: PiProgram::from_home(&home),
        requests: RequestFolder::new(find_request_folder(&home)),
        parked: ParkedFolder::new(state_folder.join("hub/parked")),
        own_pane: env::var("HERDR_PANE_ID").ok(),
        own_session: programs::find_own_session(|variable| env::var(variable).ok()),
        state_folder,
        runs_folder: local_state,
        pr_list: find_pr_list(&home),
        projects_file: home.join(".config/pde/hub-projects.toml"),
        route_script: RouteScript {
            program: PathBuf::from("python3"),
            script: home.join(".agents/skills/model-routing/scripts/pde_route.py"),
        },
        reopen_poll: REOPEN_POLL,
    }
}

/// Reads every other outside value one command may need. No read
/// here fails. Each value is raw, and the command that needs it
/// checks it.
fn read_invocation(owned_tools: &OwnedTools) -> Invocation<'_> {
    let home = read_home();
    Invocation {
        tools: owned_tools.lend(),
        // An empty `HUB_RUN` counts as not set, so no wait saves an empty
        // run folder.
        hub_run: env::var_os("HUB_RUN").filter(|run| !run.is_empty()),
        local_state: home.join(".local/state"),
        now: Zoned::now(),
        poll_seconds: env::var_os("HUB_POLL_SECONDS"),
        this_program: env::current_exe(),
        current_folder: env::current_dir(),
        week_baselines: find_week_baselines(&home),
        factory_file: find_factory_file(&home),
        open_input: open_standard_input,
        read_owned_tools,
        home,
    }
}

/// Returns `HOME`, or an empty path when it is not set.
fn read_home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

/// Locks standard input for a command that reads it, such as
/// `hub report`.
fn open_standard_input() -> Box<dyn BufRead> {
    Box::new(io::stdin().lock())
}

/// Returns Herdr's socket from `HERDR_SOCKET_PATH`, which Herdr sets in
/// its panes and in commands its key bindings run, else Herdr's own
/// default path.
fn find_socket(home: &Path) -> PathBuf {
    match env::var_os("HERDR_SOCKET_PATH") {
        Some(socket) => PathBuf::from(socket),
        None => home.join(".config/herdr/herdr.sock"),
    }
}

/// Returns the folder that holds every tool's approval requests. Like
/// the programs that save them, it uses `XDG_STATE_HOME` when that is
/// set and not empty, else `~/.local/state`.
fn find_request_folder(home: &Path) -> PathBuf {
    let state_home = env::var_os("XDG_STATE_HOME")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".local/state"), PathBuf::from);
    state_home.join("pde/approval")
}

/// Returns the list the `prs` tool caches. Like Go's
/// `os.UserCacheDir`, which `prs` uses, it looks in `XDG_CACHE_HOME`
/// when that is set and not empty, else in `~/.cache`.
fn find_pr_list(home: &Path) -> PathBuf {
    let cache_home = env::var_os("XDG_CACHE_HOME")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".cache"), PathBuf::from);
    cache_home.join("prs/list.json")
}

/// Returns the file of the user's own baselines for `hub week`. It
/// looks in `XDG_CONFIG_HOME` when that is set and not empty, else in
/// `~/.config`.
fn find_week_baselines(home: &Path) -> PathBuf {
    let config_home = env::var_os("XDG_CONFIG_HOME")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from);
    config_home.join("hub/week-baselines")
}

/// Returns the factory file of check profiles. Like the week
/// baselines, it looks in `XDG_CONFIG_HOME` when that is set and not
/// empty, else in `~/.config`.
fn find_factory_file(home: &Path) -> PathBuf {
    let config_home = env::var_os("XDG_CONFIG_HOME")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from);
    config_home.join("pde/hub-factory.toml")
}
