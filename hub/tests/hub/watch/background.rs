//! Tests of the work in `src/watch/background.rs`.

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use hub::watch::background::start_in_background;

use crate::common::TempFolder;

/// The watch must outlive the harness command that started it.
/// OpenCode and Claude Code stop a command by signalling its process
/// group, so a watch left in that group would stop with no notice. The
/// test reads the program's output from the log, so output that misses
/// the log fails it too.
#[test]
fn start_in_background_leads_own_process_group() {
    let folder = TempFolder::new();
    let log = folder.path().join("watch.log");
    let args: [OsString; 2] = ["-c".into(), "echo $$ $(ps -o pgid= -p $$)".into()];

    let mut child = start_in_background(Path::new("/bin/sh"), &args, &log).unwrap();
    child.wait().unwrap();

    let written = fs::read_to_string(&log).unwrap();
    let ids: Vec<&str> = written.split_whitespace().collect();
    assert_eq!(ids.len(), 2, "{written}");
    assert_eq!(ids[0], ids[1], "{written}");
}
