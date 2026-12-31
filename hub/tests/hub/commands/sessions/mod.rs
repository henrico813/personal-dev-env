//! Lists the test files of the sessions commands, and holds the helpers
//! that tests in more than one file share.

mod adopt;
mod alive;
mod clean;
mod handoff;
mod launch;
mod park;
mod queue;
mod start;
mod status;
mod stop;

use std::fs;
use std::path::Path;

use hub::external::herdr::{Agent, AgentStatus};
use hub::messages::delivery::{SendRequest, run_send};
use hub::shared::{HubError, Outcome};
use serde_json::{Value, json};

use crate::common::{TestTools, make_agent, make_time, write_opencode_session};

/// The worker every test here parks or reopens.
pub const WORKER: &str = "demo-kb-007-impl";

/// Parks WORKER as the tidy pass leaves it, with a record for session
/// `ses_007` on card DEMO-KB-007 and the session's row in the OpenCode
/// database with its folder. Once an agent starts, Herdr shows WORKER
/// idle with `session_id`.
pub fn park_worker(test_tools: &mut TestTools, session_id: &str) {
    let parked = test_tools.state_folder().join("hub/parked");
    fs::create_dir_all(&parked).unwrap();
    let record = json!({
        "name": WORKER,
        "session_id": "ses_007",
        "card": "DEMO-KB-007",
        "workspace_label": "DEMO-KB-007 impl",
        "parked_at": "2026-11-10T22:41:00Z",
    });
    fs::write(parked.join(format!("{WORKER}.json")), record.to_string()).unwrap();
    write_opencode_session(
        &test_tools.build_opencode_path(),
        "ses_007",
        Path::new("/home/u/wt/demo-kb-007"),
    );
    test_tools.herdr.after_start = vec![Agent {
        session_id: Some(session_id.to_owned()),
        ..make_agent(WORKER, AgentStatus::Idle)
    }];
}

/// Runs `hub send WORKER TEXT` on this machine at `22:14`.
pub fn send_to_worker(test_tools: &TestTools, text: &str) -> Result<Outcome, HubError> {
    let request = SendRequest {
        name: WORKER.parse().unwrap(),
        machine: None,
        text: text.to_owned(),
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_send(&test_tools.tools(), &test_tools.run(), &request, &now)
}

/// Returns NAME's parked record as JSON, or `None` when it has none.
pub fn read_parked_record(test_tools: &TestTools, name: &str) -> Option<Value> {
    let path = test_tools
        .state_folder()
        .join(format!("hub/parked/{name}.json"));
    let text = fs::read_to_string(path).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

/// Returns the run folder's `notes.md`, or empty text.
pub fn read_notes(run_path: &Path) -> String {
    fs::read_to_string(run_path.join("notes.md")).unwrap_or_default()
}
