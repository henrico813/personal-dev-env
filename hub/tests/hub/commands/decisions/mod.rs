//! Lists the test files of the decisions commands, and holds the
//! helpers that tests in more than one file share.

mod answer;
mod approval;
mod ask;
mod brief;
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
use jiff::Zoned;
use serde_json::{Value, json};

use crate::common::{TestTools, make_agent};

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

/// Sends `call_text` to `hub approval` and returns its reply. `runs_folder`
/// is the folder hubs make their run folders in.
pub fn send_call(runs_folder: &Path, step: AdapterStep, call_text: &str) -> Value {
    let outcome = run_approval_adapter(step, call_text, runs_folder, &Zoned::now()).unwrap();
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// Sends one call to `hub approval` for the folder at `folder`, where hubs
/// make their run folders in `runs_folder`. `body` is the request file for
/// prepare, or the saved payload for run.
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
