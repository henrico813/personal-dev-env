//! Lists the test files of the decisions commands, and holds the
//! helpers that tests in more than one file share.

mod answer;
mod approval;
mod artifacts;
mod ask;
mod brief;
mod goals;
mod groom;
mod picks;
mod requests;
mod rules;
mod waiting;

use std::fs;
use std::path::{Path, PathBuf};

use hub::decisions::adapters::AdapterStep::{self, Prepare, Run};
use hub::decisions::adapters::run_approval_adapter;
use hub::external::cards::{CardKey, CardNote, OpenItem};
use hub::external::herdr::AgentStatus;
use serde_json::{Value, json};

use crate::common::{TestTools, make_agent, make_time};

/// Doubles with the card `DEMO-KB-007`, which shows `note`.
pub fn make_tools_with_card(note: CardNote) -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), note);
    test_tools
}

/// The key of the card in `make_tools_with_card`.
pub fn make_demo_key() -> CardKey {
    "DEMO-KB-007".parse().unwrap()
}

/// Returns open question Q`number` asked on 2026-11-24, with `lines`
/// after its title.
pub fn make_item(number: u32, title: &str, lines: &[&str]) -> OpenItem {
    OpenItem {
        number,
        asked: Some("2026-11-24".parse().unwrap()),
        text: title.to_owned(),
        lines: lines.iter().map(|line| (*line).to_owned()).collect(),
    }
}

/// Doubles with one idle session, `docs-fix`, and no card.
pub fn make_tools_with_session() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("docs-fix", AgentStatus::Idle));
    test_tools
}

/// A rule the tests approve.
pub const DAY_RULE: &str = "- keep app logs for a day";

/// A second rule, for tests that need two.
pub const WEEK_RULE: &str = "- keep app logs for a week";

/// A third rule, which `change` writes in place of another.
pub const HOUR_RULE: &str = "- keep app logs for an hour";

/// Makes an empty folder in the test's temporary folder. Returns its path
/// with every link resolved, as a card shows it.
pub fn make_folder(test_tools: &TestTools, name: &str) -> PathBuf {
    let folder = test_tools.path().join(name);
    fs::create_dir(&folder).unwrap();
    fs::canonicalize(folder).unwrap()
}

/// Makes an empty run folder named as hubs name theirs, `herdr-hub.NAME`.
pub fn make_hub_folder(test_tools: &TestTools, name: &str) -> PathBuf {
    make_folder(test_tools, &format!("herdr-hub.{name}"))
}

/// The time `send_call` gives `hub approval`, which an approved auto run
/// records as `2026-11-11 22:14`.
pub const ADAPTER_NOW: &str = "2026-11-11T22:14:00+00:00[UTC]";

/// Sends `call_text` to `hub approval` at `ADAPTER_NOW` and returns its
/// reply. `runs_folder` is the folder hubs make their run folders in, and
/// the projects file is `hub-projects.toml` in it.
pub fn send_call(runs_folder: &Path, step: AdapterStep, call_text: &str) -> Value {
    let now = make_time(ADAPTER_NOW);
    let projects_file = runs_folder.join("hub-projects.toml");
    let outcome = run_approval_adapter(step, call_text, runs_folder, &projects_file, &now).unwrap();
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// Sends one call to `hub approval` as pdev's `request` does for the request
/// `demo-request` in the folder at `folder`, where hubs make their run
/// folders in `runs_folder`. `body` is the request file for prepare, or the
/// saved payload for run.
pub fn call_adapter_in(
    runs_folder: &Path,
    folder: &Path,
    step: AdapterStep,
    action: &str,
    body: Value,
) -> Value {
    let mut call = json!({
        "protocol": 1,
        "tool": "hub-rules",
        "action": action,
        "directory": folder,
        "request_id": "demo-request",
    });
    let key = match step {
        Prepare => "input",
        Run => "payload",
    };
    call[key] = body;
    send_call(runs_folder, step, &call.to_string())
}

/// Sends one call as `call_adapter_in` does, for a folder that
/// `make_hub_folder` made. Hubs make their run folders in the folder above it.
pub fn call_adapter(folder: &Path, step: AdapterStep, action: &str, body: Value) -> Value {
    call_adapter_in(folder.parent().unwrap(), folder, step, action, body)
}

/// Takes a change through both steps, as `request` does when the user says
/// yes, and returns run's reply.
pub fn approve_change(folder: &Path, action: &str, change: Value) -> Value {
    let prepared = call_adapter(folder, Prepare, action, change);
    assert_eq!(prepared.get("refused"), None, "prepare refused {action}");
    call_adapter(folder, Run, action, prepared["payload"].clone())
}

/// A stand-in for pdev's `request`, written in the test folder. It saves
/// what hub handed it in the folder it runs in (`args.txt`,
/// `request.json`), runs the built `hub approval prepare` on it into
/// `prepared.json`, and exits 3 for no answer yet, or 2 after a refusal.
/// That `hub` looks for run folders in `.local/state` under the test
/// folder. The `set_request_*` helpers of the rules tests change what it
/// prints and how it exits.
pub fn write_fake_request(test_tools: &TestTools) -> PathBuf {
    let text = "#!/bin/sh\n\
         here=$(dirname \"$0\")\n\
         args=\n\
         while [ $# -gt 1 ]; do args=\"$args $1\"; action=$1; shift; done\n\
         echo \"${args# }\" > args.txt\n\
         cat \"$1\" > request.json\n\
         printf '{\"protocol\":1,\"action\":\"%s\",\"directory\":\"%s\",\"input\":%s}' \
         \"$action\" \"$PWD\" \"$(cat request.json)\" \
         | HOME=\"$here\" \"HUB\" approval prepare > prepared.json\n\
         if [ -f \"$here/request-complaint\" ]; then cat \"$here/request-complaint\" >&2;\n\
         else echo 'request: waiting' >&2; fi\n\
         if [ -f \"$here/request-output\" ]; then cat \"$here/request-output\"; fi\n\
         if [ -f \"$here/request-kills-hub\" ]; then kill -KILL $PPID; fi\n\
         if [ -f \"$here/request-kills-itself\" ]; then kill -KILL $$; fi\n\
         if [ -f \"$here/request-exit\" ]; then exit \"$(cat \"$here/request-exit\")\"; fi\n\
         if grep -q '\"refused\"' prepared.json; then exit 2; fi\n\
         exit 3\n"
        .replace("HUB", env!("CARGO_BIN_EXE_hub"));
    test_tools.write_executable("request", &text)
}
