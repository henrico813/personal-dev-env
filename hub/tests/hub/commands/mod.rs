//! Lists the test folder of each capability, and the doubles the
//! command tests pass to `commands::run`.

mod auto;
mod board;
mod cli;
mod decisions;
mod gate;
mod history;
mod layout;
mod messages;
mod presence;
mod sessions;
mod watch;

use std::io::{self, BufRead};
use std::iter;
use std::path::Path;
use std::thread;
use std::time::Duration;

use clap::Parser;
use hub::commands::cli::Cli;
use hub::commands::invocation::Invocation;
use hub::shared::{HubError, OwnedTools};
use serde_json::json;

use crate::common::{TestTools, make_time, read_script_calls};

/// An `Invocation` with TEST_TOOLS at 22:14, no `HUB_RUN` and no
/// `HUB_POLL_SECONDS`, empty standard input, and no path for this
/// program, so no watch restarts unless a test sets one.
pub fn make_invocation(test_tools: &TestTools) -> Invocation<'_> {
    Invocation {
        tools: test_tools.tools(),
        hub_run: None,
        local_state: test_tools.path().to_owned(),
        home: test_tools.path().to_owned(),
        now: make_time("2026-11-11T22:14:00+00:00[UTC]"),
        poll_seconds: None,
        this_program: Err(io::Error::from(io::ErrorKind::NotFound)),
        current_folder: Ok(test_tools.path().to_owned()),
        week_baselines: test_tools.path().join("week-baselines.toml"),
        factory_file: test_tools.path().join("hub-factory.toml"),
        open_input: open_empty_input,
        read_owned_tools: refuse_owned_tools,
    }
}

/// Parses `hub ARGS` as the command line does and runs it, returning
/// the lines it would print.
pub fn run_hub(invocation: &Invocation<'_>, args: &[&str]) -> Result<Vec<String>, HubError> {
    let cli = Cli::try_parse_from(iter::once("hub").chain(args.iter().copied())).unwrap();
    hub::commands::run(&cli, invocation).map(|outcome| outcome.lines)
}

/// Names the hub `kanban-hub-1` in the run's log, as `hub watch start`
/// does, so a worker's next step restarts a dead watch.
pub fn name_watched_hub(test_tools: &TestTools) {
    let started =
        json!({"at": "2026-11-11T08:00:00Z", "event": "watch_started", "hub": "kanban-hub-1"});
    std::fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{started}\n"),
    )
    .unwrap();
}

/// Returns the calls a stand-in program started in the background
/// logged, waiting up to five seconds for the first.
pub fn wait_for_script_calls(script: &Path) -> Vec<Vec<String>> {
    for _ in 0..100 {
        let calls = read_script_calls(script);
        if !calls.is_empty() {
            return calls;
        }
        thread::sleep(Duration::from_millis(50));
    }
    Vec::new()
}

/// Standard input with nothing in it.
fn open_empty_input() -> Box<dyn BufRead> {
    Box::new(io::empty())
}

/// Stands in for the live board's second set of tools, which no
/// command test starts.
fn refuse_owned_tools(_: &Cli) -> OwnedTools {
    panic!("command tests do not run the live board")
}
