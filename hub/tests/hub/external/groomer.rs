//! Tests of the groomer in `src/external/groomer.rs`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use hub::external::groomer::{GroomRequest, Groomer, OpenCodeGroomer};
use serde_json::{Value, json};

use crate::common::TempFolder;

/// Writes a stand-in for `opencode` that runs `body` as a shell script.
fn write_program(folder: &TempFolder, body: &str) -> PathBuf {
    let program = folder.path().join("fake-opencode");
    fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// A request for the model `demo/small` with a one-line bundle.
fn make_request() -> GroomRequest {
    GroomRequest {
        model: "demo/small".to_owned(),
        message: "Suggest cards.".to_owned(),
        bundle: "## Goals\n".to_owned(),
    }
}

/// The groomer runs with no one watching, so its permission rules are
/// its one safety. The last matching rule wins, so a file in the wrong
/// place, one more allowed tool, or a `.env` deny lost or moved before
/// an `allow` could change the user's repository or send a secret to
/// the model's provider.
#[test]
fn open_code_groomer_denies_all_but_reads() {
    let folder = TempFolder::new();
    let program = write_program(&folder, "cat .opencode/opencode.json");
    let groomer = OpenCodeGroomer::new(program, folder.path().join("hub"));

    let reply = groomer.suggest(&make_request()).unwrap();

    let config: Value = serde_json::from_str(&reply).unwrap();
    let expected = json!([
        {"action": "*", "resource": "*", "effect": "deny"},
        {"action": "read", "resource": "*", "effect": "allow"},
        {"action": "read", "resource": "*.env", "effect": "deny"},
        {"action": "read", "resource": "*.env.*", "effect": "deny"},
        {"action": "glob", "resource": "*", "effect": "allow"},
        {"action": "skill", "resource": "*", "effect": "allow"},
        {"action": "external_directory", "resource": "*", "effect": "allow"}
    ]);
    assert_eq!(config["permissions"], expected);
}

/// The session reads the goals and drafts only from `bundle.md`, and
/// takes the model and task from its arguments. A lost file or
/// argument gives a session that grooms nothing or the wrong model.
#[test]
fn open_code_groomer_passes_bundle_and_message() {
    let folder = TempFolder::new();
    let program = write_program(&folder, "cat bundle.md\necho \"args: $*\"");
    let groomer = OpenCodeGroomer::new(program, folder.path().join("hub"));

    let reply = groomer.suggest(&make_request()).unwrap();

    assert_eq!(
        reply,
        "## Goals\nargs: run --standalone -m demo/small --file bundle.md Suggest cards.\n"
    );
}

/// The session's folder holds the user's goals and drafts as
/// `bundle.md`. A session that fails must not leave them on disk.
#[test]
fn open_code_groomer_removes_folder_after_failure() {
    let folder = TempFolder::new();
    let program = write_program(&folder, "echo 'model not found' >&2\nexit 1");
    let work_root = folder.path().join("hub");
    let groomer = OpenCodeGroomer::new(program, work_root.clone());

    groomer.suggest(&make_request()).unwrap_err();

    let left_behind: Vec<_> = fs::read_dir(&work_root).unwrap().collect();
    assert!(left_behind.is_empty(), "{left_behind:?}");
}
