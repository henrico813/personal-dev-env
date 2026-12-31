//! Tests of `hub wait`.

use crate::commands::{make_invocation, name_watched_hub, run_hub, wait_for_script_calls};
use crate::common::TestTools;

/// A worker's wait restarts a dead watch, since only the watch ends the
/// wait and wakes the worker.
#[test]
fn wait_restarts_dead_watch() {
    let test_tools = TestTools::new();
    name_watched_hub(&test_tools);
    let program = test_tools.write_script("hub", "", "", 0);
    let mut invocation = make_invocation(&test_tools);
    invocation.this_program = Ok(program.clone());
    let run = test_tools.run_path();
    let pid = std::process::id().to_string();
    let args = [
        "wait",
        "docs-fix",
        "--pid",
        &pid,
        "--deadline",
        "30",
        "--run",
        run.to_str().unwrap(),
    ];

    let lines = run_hub(&invocation, &args).unwrap();

    assert!(
        lines.contains(&"hub watch restarted".to_owned()),
        "{lines:?}"
    );
    assert_eq!(wait_for_script_calls(&program), [["watch", "run"]]);
}
