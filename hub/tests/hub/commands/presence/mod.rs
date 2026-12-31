//! Lists the test files of the presence commands, and holds the helpers
//! that tests in more than one file share.

mod away;
mod back;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::common::TestTools;

/// The test's `away.json`, in its own state folder.
pub fn build_away_path(test_tools: &TestTools) -> PathBuf {
    test_tools.state_folder().join("away.json")
}

/// Reads a JSON file, such as the test's `away.json`.
pub fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}
