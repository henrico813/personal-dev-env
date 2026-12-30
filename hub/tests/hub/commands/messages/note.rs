//! Tests of `hub note`.

use std::fs;

use hub::messages::reports::run_note;

use crate::common::{TestTools, make_time};

/// Hubs typed note times by hand, up to two and a half hours off, and
/// a log over several days had no dates. The note takes the real local
/// time, and a date heading starts each new day once.
#[test]
fn run_note_stamps_time_and_day_heading() {
    let test_tools = TestTools::new();
    let notes = test_tools.run_path().join("notes.md");
    fs::write(&notes, "## 2026-11-10\n- 2350 late line\n").unwrap();

    let first = run_note(
        &test_tools.run(),
        "first line",
        &make_time("2026-11-11T00:05:00+00:00[UTC]"),
    )
    .unwrap();
    run_note(
        &test_tools.run(),
        "second line",
        &make_time("2026-11-11T00:10:00+00:00[UTC]"),
    )
    .unwrap();

    assert_eq!(first.lines, ["noted 0005"]);
    assert_eq!(
        fs::read_to_string(&notes).unwrap(),
        "## 2026-11-10\n- 2350 late line\n## 2026-11-11\n- 0005 first line\n- 0010 second line\n"
    );
}
