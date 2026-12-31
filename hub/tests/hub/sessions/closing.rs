//! Tests of the work in `src/sessions/closing.rs`.

use std::fs;

use hub::external::cards::Stage;
use hub::sessions::closing::run_clean_listed;
use hub::shared::run_folder::RunFolder;
use serde_json::json;

use crate::common::{TestTools, make_time};
use crate::sessions::add_finished_worker;

/// The board's y cleans only the sessions its dialog listed. A session
/// that became safe to close after the list was made must stay open,
/// or y would close a tab the user never saw named. The listed session
/// reported to another hub's run, since the dialog lists every hub's.
/// An unlisted session in the listed one's tab keeps that tab too.
#[test]
fn run_clean_listed_keeps_unlisted_sessions_open() {
    let cases = [
        (
            "own-tab",
            "w1:t-demo-kb-002-impl",
            vec!["closed demo-kb-001-impl: DEMO-KB-001 done"],
            vec!["w1:t-demo-kb-001-impl"],
        ),
        (
            "shared-tab",
            "w1:t-demo-kb-001-impl",
            vec![
                "kept demo-kb-001-impl: unnamed agent in pane w1:demo-kb-002-impl",
                "nothing to close",
            ],
            Vec::new(),
        ),
    ];

    for (case_name, unlisted_tab, expected_lines, expected_closed) in cases {
        let mut test_tools = TestTools::new();
        add_finished_worker(
            &mut test_tools,
            "demo-kb-001-impl",
            "DEMO-KB-001",
            Stage::Done,
        );
        add_finished_worker(
            &mut test_tools,
            "demo-kb-002-impl",
            "DEMO-KB-002",
            Stage::Done,
        );
        test_tools.herdr.agents[1].tab_id = unlisted_tab.to_owned();
        let other_run = test_tools.path().join("other-run");
        fs::create_dir(&other_run).unwrap();
        let archive = "report-demo-kb-001-impl.2214.read";
        fs::rename(test_tools.run_path().join(archive), other_run.join(archive)).unwrap();
        let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

        let outcome = run_clean_listed(
            &test_tools.tools(),
            &test_tools.run(),
            &[],
            &["demo-kb-001-impl".to_owned()],
            &now,
        )
        .unwrap();

        assert_eq!(outcome.lines, expected_lines, "{case_name}");
        assert_eq!(
            *test_tools.herdr.closed_tabs.borrow(),
            expected_closed,
            "{case_name}"
        );
    }
}

/// The board's y cleans in the first running hub's run, but a worker
/// reports only to its own hub. A read in another running hub's run
/// must count as the worker's finish too, or y closes the tab of a
/// worker its hub read 5 minutes ago, before the user saw its last
/// message.
#[test]
fn run_clean_listed_counts_other_runs_reads() {
    let mut test_tools = TestTools::new();
    let name = "demo-kb-001-impl";
    add_finished_worker(&mut test_tools, name, "DEMO-KB-001", Stage::Done);
    let other_run = test_tools.path().join("other-run");
    fs::create_dir(&other_run).unwrap();
    let read = json!({
        "at": "2026-11-11T22:09:00Z",
        "event": "read",
        "name": name,
        "archive": "report-demo-kb-001-impl.2214.read",
    });
    fs::write(other_run.join("events.jsonl"), format!("{read}\n")).unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_clean_listed(
        &test_tools.tools(),
        &test_tools.run(),
        &[RunFolder::open(&other_run).unwrap()],
        &[name.to_owned()],
        &now,
    )
    .unwrap();

    assert_eq!(
        outcome.lines,
        [
            "kept demo-kb-001-impl: finished, 5 min left",
            "nothing to close"
        ]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}
