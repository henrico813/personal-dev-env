//! Tests of `hub at`.

use std::path::PathBuf;

use hub::messages::timed::{AtRequest, run_at};
use hub::shared::HubError;

use crate::commands::messages::make_docs_fix_recipients;
use crate::commands::{make_invocation, run_hub};
use crate::common::{TestTools, make_time};

/// `--all` stores the message for every live worker. Read as no names,
/// the message would go to nobody.
#[test]
fn at_all_sends_to_every_live_worker() {
    let test_tools = TestTools::new();
    let message = test_tools.path().join("resume.md");
    std::fs::write(&message, "Resume your work.\n").unwrap();
    let run = test_tools.run_path();
    let args = [
        "at",
        "23:00",
        "--all",
        "--file",
        message.to_str().unwrap(),
        "--run",
        run.to_str().unwrap(),
    ];

    let lines = run_hub(&make_invocation(&test_tools), &args).unwrap();

    assert!(
        lines[0].starts_with("at 23:00 to every live worker: "),
        "{lines:?}"
    );
}

/// `run_at` must refuse a time already past today and store nothing.
/// Taken as tomorrow, a message meant for 20:00 would go out a day
/// late.
#[test]
fn run_at_refuses_time_already_past() {
    let test_tools = TestTools::new();
    let request = AtRequest {
        time: "20:00".parse().unwrap(),
        to: make_docs_fix_recipients(),
        file: PathBuf::from("/tmp/resume.md"),
        text: "Resume work.".to_owned(),
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let result = run_at(&test_tools.run(), request, &now);

    assert!(matches!(result, Err(HubError::Usage(_))));
    assert!(!test_tools.run_path().join("timed").exists());
}
