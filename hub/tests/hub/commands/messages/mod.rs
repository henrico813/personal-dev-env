//! Lists the test files of the messages commands, and holds the helpers
//! that tests in more than one file share.

mod at;
mod inbox;
mod note;
mod read;
mod report;
mod send;

use std::fs;
use std::path::Path;

use hub::messages::delivery::{SendRequest, run_send};
use hub::messages::timed::Recipients;
use hub::shared::{HubError, Outcome, Tools};
use serde_json::Value;

use crate::common::{TestTools, make_time};

/// Names one session, as `--to docs-fix` does.
pub fn make_docs_fix_recipients() -> Recipients {
    Recipients::Names(vec!["docs-fix".to_owned()])
}

/// Runs `hub send NAME TEXT` on this machine at `22:14`.
pub fn send(
    tools: &Tools<'_>,
    test_tools: &TestTools,
    name: &str,
    text: &str,
) -> Result<Outcome, HubError> {
    let request = SendRequest {
        name: name.parse().unwrap(),
        machine: None,
        text: text.to_owned(),
    };
    run_send(
        tools,
        &test_tools.run(),
        &request,
        &make_time("2026-11-11T22:14:00+00:00[UTC]"),
    )
}

/// Returns the file names in the run folder's `sends/`, sorted.
pub fn list_send_files(run_path: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(run_path.join("sends"))
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Returns the message JSON in one file of `sends/`.
pub fn read_send_file(run_path: &Path, file_name: &str) -> Value {
    let text = fs::read_to_string(run_path.join("sends").join(file_name)).unwrap();
    serde_json::from_str(&text).unwrap()
}
