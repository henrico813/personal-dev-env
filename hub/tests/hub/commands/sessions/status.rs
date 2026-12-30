//! Tests of `hub status`.

use std::fs::{self, File};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime};

use hub::external::cards::{CardNote, OpenItem, SkippedNote, Stage};
use hub::external::herdr::{Agent, AgentKind, AgentStatus, Workspace};
use hub::external::programs::Programs;
use hub::external::programs::pi::PiProgram;
use hub::sessions::status_table::run_status;
use hub::shared::Tools;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::common::{
    InMemoryProgram, TempFolder, TestTools, make_agent, make_card_repo, make_time, make_time_1830,
};

/// Only commands that wait, such as `hub next`, read `HUB_POLL_SECONDS`.
/// A bad value must not stop `hub status`, which a hub runs far more often.
#[test]
fn hub_status_ignores_bad_poll_seconds() {
    let folder = TempFolder::new();
    let missing = folder.path().join("missing-run");

    let output = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["status", "--run"])
        .arg(&missing)
        .env_clear()
        .env("HOME", folder.path())
        .env("HUB_POLL_SECONDS", "soon")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no run folder at"), "{stderr}");
    assert!(!stderr.contains("HUB_POLL_SECONDS"), "{stderr}");
}

/// Runs `run_status` for JSON and returns what it printed.
fn read_status_json(test_tools: &TestTools) -> Value {
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    let outcome = run_status(&test_tools.tools(), &test_tools.run(), true, &now).unwrap();
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// Returns each session row's name, state and WHY cell.
fn list_rows(status: &Value) -> Vec<(String, String, String)> {
    status["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let read_cell = |field: &str| row[field].as_str().unwrap().to_owned();
            (read_cell("name"), read_cell("state"), read_cell("why"))
        })
        .collect()
}

/// Writes a parked record as the later parking step will, with the
/// fields reopening needs.
fn write_parked_record(test_tools: &TestTools, name: &str, card: &str) {
    let parked = test_tools.state_folder().join("hub/parked");
    fs::create_dir_all(&parked).unwrap();
    let record = json!({
        "name": name,
        "kind": "opencode",
        "session_id": format!("ses_{name}"),
        "folder": "/home/u/wt",
        "card": card,
        "workspace_label": card,
        "parked_at": "2026-11-10T22:41:00Z",
    });
    fs::write(parked.join(format!("{name}.json")), record.to_string()).unwrap();
}

/// `run_status` is the one place the hub sees every session and what
/// waits on whom. The hub's own pane as a row could later close the
/// hub itself, and a session left out is one nobody watches. Each
/// source must reach its row. A pending approval from a worker's pane
/// keeps it open. A message a killed process left half sent shows as
/// unsure. A hub a handoff named closes. A parked record shows with
/// its time. A worker whose name holds the key of no card in `card list`
/// is a session with no card, so it closes once its report is read. A
/// card needing the user's review, with an open question, shows its
/// worker as `flagged`, or the tidy pass parks a worker whose question
/// the user has not answered.
#[test]
fn run_status_rows_cover_sessions_not_hub() {
    // The hub's own pane, the old hub it took over from, a working
    // worker, a finished worker whose approval waits, and a session
    // with a half-sent message.
    let mut test_tools = TestTools::new();
    test_tools.own_pane = Some("w1:kanban-hub-18".to_owned());
    // A folder outside any repository, where git finds nothing to keep.
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-18", AgentStatus::Working),
        Agent {
            session_id: Some("ses_hub-16".to_owned()),
            ..make_agent("kanban-hub-16", AgentStatus::Idle)
        },
        make_agent("demo-kb-009-auto", AgentStatus::Working),
        Agent {
            session_id: Some("ses_007".to_owned()),
            folders: vec![plain_folder.clone()],
            ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
        },
        make_agent("docs-fix", AgentStatus::Idle),
        Agent {
            session_id: Some("ses_005".to_owned()),
            folders: vec![plain_folder.clone()],
            ..make_agent("demo-kb-005-impl", AgentStatus::Idle)
        },
        Agent {
            folders: vec![plain_folder],
            ..make_agent("demo-kb-012-impl", AgentStatus::Idle)
        },
    ];
    test_tools.cards.stages = [
        ("DEMO-KB-005".to_owned(), Stage::InReview),
        ("DEMO-KB-007".to_owned(), Stage::InReview),
        ("DEMO-KB-009".to_owned(), Stage::Active),
        ("DEMO-KB-081".to_owned(), Stage::InReview),
    ]
    .into();
    for key in ["DEMO-KB-007", "DEMO-KB-009", "DEMO-KB-081"] {
        test_tools
            .cards
            .card_notes
            .insert(key.to_owned(), CardNote::default());
    }
    test_tools.cards.card_notes.insert(
        "DEMO-KB-005".to_owned(),
        CardNote {
            open_questions: vec![OpenItem {
                number: 1,
                asked: Some("2026-11-11".parse().unwrap()),
                text: "Which bucket?".to_owned(),
                lines: Vec::new(),
            }],
            ..CardNote::default()
        },
    );
    let run_path = test_tools.run_path();
    fs::write(
        run_path.join("report-demo-kb-007-impl.2214.read"),
        "PR opened.\n",
    )
    .unwrap();
    fs::write(
        run_path.join("report-demo-kb-012-impl.2210.read"),
        "Tests added.\n",
    )
    .unwrap();
    let handoff = json!({
        "at": "2026-11-11T21:08:00Z",
        "event": "handoff",
        "old": "kanban-hub-16",
        "old_session": "ses_hub-16",
        "tab": "w1:t9",
        "new": "kanban-hub-18",
    });
    fs::write(run_path.join("events.jsonl"), format!("{handoff}\n")).unwrap();
    // The approval request came from the finished worker's pane.
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    let request = json!({"version": 1, "state": "pending", "pane_id": "w1:demo-kb-007-impl"});
    fs::write(requests.join("req1.json"), request.to_string()).unwrap();
    // A `.sending` file is what a process killed mid-send leaves.
    fs::create_dir(run_path.join("sends")).unwrap();
    fs::write(
        run_path.join("sends/docs-fix.20261111-221400.1.sending"),
        r#"{"name":"docs-fix","machine":null,"text":"Rebase.","created":"2026-11-11T22:14:00Z"}"#,
    )
    .unwrap();
    write_parked_record(&test_tools, "demo-kb-081-auto", "DEMO-KB-081");

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [
            (
                "demo-kb-009-auto".to_owned(),
                "working".to_owned(),
                "-".to_owned()
            ),
            ("docs-fix".to_owned(), "hub".to_owned(), "unsure".to_owned()),
            (
                "demo-kb-005-impl".to_owned(),
                "flagged".to_owned(),
                "open question".to_owned(),
            ),
            (
                "demo-kb-007-impl".to_owned(),
                "kept".to_owned(),
                "approval waits".to_owned(),
            ),
            (
                "demo-kb-012-impl".to_owned(),
                "to-close".to_owned(),
                "report read".to_owned(),
            ),
            (
                "kanban-hub-16".to_owned(),
                "to-close".to_owned(),
                "handed off".to_owned(),
            ),
            (
                "demo-kb-081-auto".to_owned(),
                "parked".to_owned(),
                "since 11-10 22:41".to_owned(),
            ),
        ]
    );
    assert_eq!(status["sessions"][1]["unsure"], 1);
}

/// The user reads a finished session's last message in its tab, so a
/// worker whose report the hub read 6 minutes ago stays open, and so
/// does an old hub a handoff named 4 minutes ago. Each row shows the
/// minutes left, so the hub knows when it will close.
#[test]
fn run_status_keeps_sessions_finished_minutes_ago() {
    let mut test_tools = TestTools::new();
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![
        Agent {
            folders: vec![plain_folder],
            ..make_agent("docs-fix", AgentStatus::Idle)
        },
        Agent {
            session_id: Some("ses_hub-4".to_owned()),
            ..make_agent("kanban-hub-4", AgentStatus::Idle)
        },
    ];
    let run_path = test_tools.run_path();
    fs::write(run_path.join("report-docs-fix.2208.read"), "Done.\n").unwrap();
    let read = json!({
        "at": "2026-11-11T22:08:00Z",
        "event": "read",
        "name": "docs-fix",
        "archive": "report-docs-fix.2208.read",
    });
    let handoff = json!({
        "at": "2026-11-11T22:10:00Z",
        "event": "handoff",
        "old": "kanban-hub-4",
        "old_session": "ses_hub-4",
        "tab": "w1:t-kanban-hub-4",
        "new": "kanban-hub-5",
    });
    fs::write(
        run_path.join("events.jsonl"),
        format!("{read}\n{handoff}\n"),
    )
    .unwrap();

    let status = read_status_json(&test_tools);

    let make_kept_row =
        |name: &str, why: &str| (name.to_owned(), "kept".to_owned(), why.to_owned());
    assert_eq!(
        list_rows(&status),
        [
            make_kept_row("docs-fix", "finished, 4 min left"),
            make_kept_row("kanban-hub-4", "finished, 6 min left"),
        ]
    );
}

/// The hub reads every unread report on start, and a run folder holds
/// hundreds of archived ones. Listing archives as unread would bury
/// the two the hub must read.
#[test]
fn run_status_lists_only_unread_reports() {
    let test_tools = TestTools::new();
    let run_path = test_tools.run_path();
    for number in 0..50 {
        fs::write(
            run_path.join(format!("report-worker-{number:02}.1200.read")),
            "Done.\n",
        )
        .unwrap();
    }
    fs::write(run_path.join("report-demo-kb-007-impl.md"), "PR opened.\n").unwrap();
    fs::write(run_path.join("report-docs-fix.md"), "Rebased.\n").unwrap();

    let status = read_status_json(&test_tools);

    assert_eq!(status["unread"], json!(["demo-kb-007-impl", "docs-fix"]));
}

/// A `Cards` call that fails, such as without a vault, must not hide the
/// sessions. The hub still sees every row, and one line says why the
/// card facts are missing. An idle worker whose report was read must
/// stay `kept`, since the tidy pass would close a `to-close` row while
/// its card may still be in progress.
#[test]
fn run_status_keeps_rows_when_card_fails() {
    let mut test_tools = TestTools::new();
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![
        make_agent("demo-kb-009-auto", AgentStatus::Working),
        Agent {
            folders: vec![plain_folder],
            ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
        },
    ];
    fs::write(
        test_tools
            .run_path()
            .join("report-demo-kb-007-impl.2214.read"),
        "PR opened.\n",
    )
    .unwrap();
    test_tools.cards.read_error = Some("card: no default vault".to_owned());
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_status(&test_tools.tools(), &test_tools.run(), false, &now).unwrap();

    assert_eq!(outcome.lines[1], "board: card: no default vault");
    assert!(
        outcome
            .lines
            .iter()
            .any(|line| line.starts_with("demo-kb-009-auto  working")),
        "{:?}",
        outcome.lines
    );
    assert!(
        outcome.lines.iter().any(
            |line| line.starts_with("demo-kb-007-impl  kept") && line.ends_with("card unknown")
        ),
        "{:?}",
        outcome.lines
    );
    assert_eq!(
        outcome.lines.last().unwrap(),
        "cards: card: no default vault"
    );
}

/// A session named `merge-553` looks like a worker, but `card list` has
/// no such card. It is a session with no card, so `run_status` must
/// show it as the user's own with no card, not tie it to a card.
#[test]
fn run_status_keeps_off_board_name_yours() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("merge-553", AgentStatus::Idle)];
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "merge-553".to_owned(),
            "kept".to_owned(),
            "yours".to_owned()
        )]
    );
    assert!(status["sessions"][0]["card"].is_null());
}

/// Work named `merge-553-impl` looks like a worker's name but has no
/// card in `card list`. The tidy pass still closes nothing while its
/// linked worktree holds uncommitted files, or the files would go with
/// the tab.
#[test]
fn run_status_keeps_off_board_dirty_worktree() {
    let mut test_tools = TestTools::new();
    let worktree = make_card_repo(&test_tools.path().join("merge-repo"))
        .join("../card-wt")
        .canonicalize()
        .unwrap();
    fs::write(worktree.join("notes.txt"), "x").unwrap();
    test_tools.herdr.agents = vec![Agent {
        folders: vec![worktree.clone()],
        ..make_agent("merge-553-impl", AgentStatus::Idle)
    }];
    fs::write(
        test_tools
            .run_path()
            .join("report-merge-553-impl.2214.read"),
        "Notes written.\n",
    )
    .unwrap();
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "merge-553-impl".to_owned(),
            "kept".to_owned(),
            format!("unsaved files in {}", worktree.display()),
        )]
    );
}

/// When `card list` fails, no name with a card shape can be checked
/// against the cards, such as `merge-553`. Its session must stay
/// `kept` as `card unknown`, or the tidy pass closes a worker whose
/// card the run cannot read.
#[test]
fn run_status_card_unknown_when_list_fails() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("merge-553", AgentStatus::Idle)];
    fs::write(
        test_tools.run_path().join("report-merge-553.2214.read"),
        "Notes done.\n",
    )
    .unwrap();
    test_tools.cards.read_error = Some("card: no default vault".to_owned());

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "merge-553".to_owned(),
            "kept".to_owned(),
            "card unknown".to_owned(),
        )]
    );
}

/// A card whose note gave no answer may still exist, and its worker may
/// still have work. Read as a missing card, the worker's read report
/// would close its tab, so it must stay `kept` as `card unknown`.
#[test]
fn run_status_skipped_card_keeps_worker() {
    let mut test_tools = TestTools::new();
    // A folder outside any repository, where git finds nothing to keep.
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![Agent {
        folders: vec![plain_folder],
        ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
    }];
    fs::write(
        test_tools
            .run_path()
            .join("report-demo-kb-007-impl.2214.read"),
        "Done.\n",
    )
    .unwrap();
    test_tools.cards.skipped = vec![SkippedNote {
        key: "DEMO-KB-007".parse().unwrap(),
        path: "/v/Demo/DEMO-KB-007 Retry.md".to_owned(),
    }];

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "demo-kb-007-impl".to_owned(),
            "kept".to_owned(),
            "card unknown".to_owned(),
        )]
    );
}

/// A skipped note is a card the hub cannot see, so the user must learn
/// which note to check. Without the line, the board looks complete
/// while one card is missing from it.
#[test]
fn run_status_names_skipped_card_in_problems() {
    let mut test_tools = TestTools::new();
    test_tools.cards.skipped = vec![SkippedNote {
        key: "DEMO-KB-007".parse().unwrap(),
        path: "/v/Demo/DEMO-KB-007 Retry.md".to_owned(),
    }];

    let status = read_status_json(&test_tools);

    assert_eq!(
        status["problems"],
        json!(["cards: skipped /v/Demo/DEMO-KB-007 Retry.md, no answer"])
    );
}

/// A request file that does not parse may be the approval a finished
/// session waits on. Every session must then stay `kept` until the
/// file is fixed. Otherwise the tidy pass could close the tab whose
/// approval still waits, and the user would lose the way back to it.
#[test]
fn run_status_bad_request_file_keeps_sessions() {
    let mut test_tools = TestTools::new();
    // A folder outside any repository, where git finds nothing to keep.
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![Agent {
        folders: vec![plain_folder],
        ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
    }];
    test_tools.cards.stages = [("DEMO-KB-007".to_owned(), Stage::Done)].into();
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    fs::write(requests.join("req1.json"), r#"{"state": "pend"#).unwrap();

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "demo-kb-007-impl".to_owned(),
            "kept".to_owned(),
            "approval waits".to_owned(),
        )]
    );
    assert_eq!(
        status["problems"],
        json!(["requests: 1 files did not parse"])
    );
}

/// A hub started without `run_handoff` leaves the older hub open, and
/// nothing closes it or starts its review. `run_status` is where the
/// hub looks after a restart, so the repair command must show there
/// too, not only in a `run_next` line printed once.
#[test]
fn run_status_names_hub_left_without_handoff() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        make_agent("kanban-hub-3", AgentStatus::Working),
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    let status = read_status_json(&test_tools);

    assert_eq!(
        status["problems"],
        json!(["no hub handoff for kanban-hub-3 -> hub adopt kanban-hub-3"])
    );
}

/// After the hub's OpenCode restarts, Herdr can drop its pane's name.
/// `run_status` must say so with the command that names it again,
/// since the hub line alone shows only `hub -`.
#[test]
fn run_status_warns_hub_pane_without_name() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![Agent {
        name: String::new(),
        ..make_agent("kanban-hub-4", AgentStatus::Working)
    }];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    let status = read_status_json(&test_tools);

    assert_eq!(
        status["problems"],
        json!(["hub pane has no name -> herdr agent rename w1:kanban-hub-4 NAME"])
    );
}

/// `run_status` must take each session's context from the program
/// layer, for the hub line and for each row. Other programs plug in
/// there, so a read around the layer would show no context for them.
#[test]
fn run_status_reads_context_from_program_layer() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        Agent {
            session_id: Some("ses_hub".to_owned()),
            ..make_agent("kanban-hub-4", AgentStatus::Working)
        },
        Agent {
            session_id: Some("ses_docs".to_owned()),
            ..make_agent("docs-fix", AgentStatus::Working)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());
    let program = InMemoryProgram {
        context_tokens: Some(131_204),
        can_start: true,
    };
    let pi = PiProgram::new(
        PathBuf::from("unused-regent"),
        PathBuf::from("unused-pi"),
        PathBuf::from("unused-sessions"),
    );
    let tools = Tools {
        programs: Programs::new([&program, &pi]),
        ..test_tools.tools()
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_status(&tools, &test_tools.run(), true, &now).unwrap();

    let status: Value = serde_json::from_str(&outcome.lines[0]).unwrap();
    let rows = status["sessions"].as_array().unwrap();
    let docs_row = rows.iter().find(|row| row["name"] == "docs-fix").unwrap();
    assert_eq!(status["hub"]["context_tokens"], json!(131_204));
    assert_eq!(docs_row["context_tokens"], json!(131_204));
}

/// A Pi hub's line and a Pi session's row must show the context of
/// their session files, read through Pi's adapter, with no problem
/// line. A Pi hub whose line shows none never hears it should hand off.
#[test]
fn run_status_reads_context_of_pi_sessions() {
    let mut test_tools = TestTools::new();
    let reply = r#"{"type":"message","id":"a1","parentId":null,"message":{"role":"assistant","usage":{"input":1000,"output":234,"cacheRead":0,"cacheWrite":0},"stopReason":"stop"}}"#;
    for name in ["pi-hub", "pi-notes"] {
        let session = test_tools.path().join(format!("{name}.jsonl"));
        fs::write(&session, format!("{reply}\n")).unwrap();
        test_tools.herdr.agents.push(Agent {
            kind: AgentKind::Pi,
            session_id: Some(session.display().to_string()),
            ..make_agent(name, AgentStatus::Idle)
        });
    }
    test_tools.own_pane = Some("w1:pi-hub".to_owned());

    let status = read_status_json(&test_tools);

    let rows = status["sessions"].as_array().unwrap();
    let notes_row = rows.iter().find(|row| row["name"] == "pi-notes").unwrap();
    assert_eq!(status["hub"]["context_tokens"], json!(1_234));
    assert_eq!(notes_row["context_tokens"], json!(1_234));
    assert_eq!(status["problems"], json!([]));
}

/// A hub that adopts an old hub after a handoff must still close the
/// hub it took over first. Before, only the hub of the last `handoff`
/// event closed, so the first old hub stayed open for good. The same
/// holds for an adopted auto hub, which hands off to no one.
#[test]
fn run_status_closes_every_handed_off_hub() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-5", AgentStatus::Working),
        Agent {
            session_id: Some("ses_hub-4".to_owned()),
            ..make_agent("kanban-hub-4", AgentStatus::Idle)
        },
        Agent {
            session_id: Some("ses_auto-2".to_owned()),
            ..make_agent("auto-hub-2", AgentStatus::Idle)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-5".to_owned());
    let events = [
        ("kanban-hub-4", "ses_hub-4", "21:08"),
        ("auto-hub-2", "ses_auto-2", "21:10"),
    ]
    .map(|(old, old_session, time)| {
        json!({
            "at": format!("2026-11-11T{time}:00Z"),
            "event": "handoff",
            "old": old,
            "old_session": old_session,
            "tab": format!("w1:t-{old}"),
            "new": "kanban-hub-5",
        })
        .to_string()
    })
    .join("\n");
    fs::write(test_tools.run_path().join("events.jsonl"), events + "\n").unwrap();

    let status = read_status_json(&test_tools);

    let make_to_close_row = |name: &str| {
        (
            name.to_owned(),
            "to-close".to_owned(),
            "handed off".to_owned(),
        )
    };
    assert_eq!(
        list_rows(&status),
        [
            make_to_close_row("auto-hub-2"),
            make_to_close_row("kanban-hub-4")
        ]
    );
}

/// A worker can finish its own card and go on to another, such as a
/// second pull request to merge. Its newest report names that card,
/// here one needing the user's review, whose pull request waits on
/// the user. While that card has not gone past the user's review in
/// `Stage` order, the session must not be `to-close` or `to-park`, or
/// the tidy pass closes a worker in the middle of its task. An older
/// report names only the card whose work is over, so reading the
/// wrong report closes the worker.
#[test]
fn run_status_follows_card_in_newest_report() {
    let mut test_tools = TestTools::new();
    // A folder outside any repository, where git finds nothing to keep.
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![Agent {
        folders: vec![plain_folder],
        ..make_agent("demo-kb-082-rebase", AgentStatus::Idle)
    }];
    test_tools.cards.stages = [
        ("DEMO-KB-082".to_owned(), Stage::Done),
        ("DEMO-KB-007".to_owned(), Stage::InReview),
    ]
    .into();
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), CardNote::default());
    // The older report, an hour before the newer one.
    let run_path = test_tools.run_path();
    let older = run_path.join("report-demo-kb-082-rebase.2110.read");
    fs::write(&older, "DEMO-KB-082 rebased and merged.\n").unwrap();
    File::options()
        .write(true)
        .open(&older)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(60 * 60))
        .unwrap();
    fs::write(
        run_path.join("report-demo-kb-082-rebase.2210.read"),
        "DEMO-KB-007: merge request sent, one more to go.\n",
    )
    .unwrap();

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "demo-kb-082-rebase".to_owned(),
            "hub".to_owned(),
            "no reply yet".to_owned(),
        )]
    );
    assert_eq!(status["sessions"][0]["card"], "DEMO-KB-007");
}

/// The approval tool marks a merge request `ran` seconds after the user
/// approves it, and the worker often files its next request soon
/// after. A session whose request changed in the last hour must stay
/// `kept`, or the tidy pass closes it between two requests and the
/// next approval has no session. The hour counts from the last change,
/// since the user may approve hours after the worker filed. A request
/// last changed two hours ago no longer keeps its session, so finished
/// tabs still close.
#[test]
fn run_status_keeps_session_with_recent_request() {
    let mut test_tools = TestTools::new();
    // A folder outside any repository, where git finds nothing to keep.
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![
        Agent {
            folders: vec![plain_folder.clone()],
            ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
        },
        Agent {
            folders: vec![plain_folder],
            ..make_agent("demo-kb-008-impl", AgentStatus::Idle)
        },
    ];
    test_tools.cards.stages = [
        ("DEMO-KB-007".to_owned(), Stage::Done),
        ("DEMO-KB-008".to_owned(), Stage::Done),
    ]
    .into();
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    let filed_age = SignedDuration::from_hours(2);
    let write_ran_request = |file: &str, pane: &str, changed_age: SignedDuration| {
        let request = json!({
            "version": 1,
            "state": "ran",
            "pane_id": pane,
            "created": (Timestamp::now() - filed_age).to_string(),
            "updated": (Timestamp::now() - changed_age).to_string(),
        });
        fs::write(requests.join(file), request.to_string()).unwrap();
    };
    // Approved and run ten minutes ago, long after it was filed.
    write_ran_request(
        "req1.json",
        "w1:demo-kb-007-impl",
        SignedDuration::from_mins(10),
    );
    write_ran_request(
        "req2.json",
        "w1:demo-kb-008-impl",
        SignedDuration::from_hours(2),
    );

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [
            (
                "demo-kb-007-impl".to_owned(),
                "kept".to_owned(),
                "request in the last hour".to_owned(),
            ),
            (
                "demo-kb-008-impl".to_owned(),
                "to-close".to_owned(),
                "card done".to_owned(),
            ),
        ]
    );
}

/// A card in progress or needing the user's review, with no running or
/// parked session, is work nobody is doing, and the hub must list it
/// as unworked. A card that already has a running or parked session
/// must not appear there, since the work is already under way.
#[test]
fn run_status_names_cards_with_no_session() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("demo-kb-007-impl", AgentStatus::Working)];
    test_tools.cards.stages = [
        ("DEMO-KB-004".to_owned(), Stage::Active),
        ("DEMO-KB-007".to_owned(), Stage::Active),
        ("DEMO-KB-010".to_owned(), Stage::InReview),
        ("DEMO-KB-011".to_owned(), Stage::Done),
    ]
    .into();
    for key in ["DEMO-KB-007", "DEMO-KB-010"] {
        test_tools
            .cards
            .card_notes
            .insert(key.to_owned(), CardNote::default());
    }
    write_parked_record(&test_tools, "demo-kb-010-auto", "DEMO-KB-010");

    let status = read_status_json(&test_tools);

    assert_eq!(
        status["no_session"],
        json!([{"card": "DEMO-KB-004", "stage": "active"}])
    );
}

/// The tidy pass will close or park a `to-close` or `to-park` row, so
/// git must look before either. A session with no card must stay while
/// the linked worktree that holds its folder has uncommitted files. A
/// git failure, in listing worktrees or inside one, or an agent Herdr
/// gave no folder, must keep its session too, since nothing is known
/// to be safe.
#[test]
fn run_status_keeps_sessions_git_cannot_clear() {
    let mut test_tools = TestTools::new();
    // A session with no card works in a linked worktree with a new file.
    let dirty_worktree = make_card_repo(&test_tools.path().join("notes-repo"))
        .join("../card-wt")
        .canonicalize()
        .unwrap();
    fs::write(dirty_worktree.join("notes.txt"), "x").unwrap();
    fs::write(
        test_tools.run_path().join("report-notes.2214.read"),
        "Notes written.\n",
    )
    .unwrap();
    // A review worker's card worktree has a broken `.git` file, so git
    // fails inside it.
    let broken_main = make_card_repo(&test_tools.path().join("broken-repo"));
    let broken_worktree = broken_main.join("../card-wt");
    fs::write(broken_worktree.join(".git"), "gitdir: /gone\n").unwrap();
    // A second review worker has no folder from Herdr. A third works
    // inside the broken worktree, where `git worktree list` fails.
    test_tools.herdr.agents = vec![
        Agent {
            folders: vec![dirty_worktree.clone()],
            ..make_agent("notes", AgentStatus::Idle)
        },
        Agent {
            session_id: Some("ses_001".to_owned()),
            folders: vec![broken_main],
            ..make_agent("demo-kb-001-impl", AgentStatus::Idle)
        },
        Agent {
            session_id: Some("ses_002".to_owned()),
            ..make_agent("demo-kb-002-impl", AgentStatus::Idle)
        },
        Agent {
            session_id: Some("ses_003".to_owned()),
            folders: vec![broken_worktree],
            ..make_agent("demo-kb-003-impl", AgentStatus::Idle)
        },
    ];
    test_tools.cards.stages = [
        ("DEMO-KB-001".to_owned(), Stage::InReview),
        ("DEMO-KB-002".to_owned(), Stage::InReview),
        ("DEMO-KB-003".to_owned(), Stage::InReview),
    ]
    .into();
    for key in ["DEMO-KB-001", "DEMO-KB-002", "DEMO-KB-003"] {
        test_tools
            .cards
            .card_notes
            .insert(key.to_owned(), CardNote::default());
    }

    let rows = list_rows(&read_status_json(&test_tools));

    assert_eq!(rows.len(), 4, "{rows:?}");
    assert_eq!(rows[0].0, "demo-kb-001-impl");
    assert_eq!(rows[0].1, "kept");
    assert!(rows[0].2.starts_with("git failed, "), "{rows:?}");
    assert_eq!(
        rows[1],
        (
            "demo-kb-002-impl".to_owned(),
            "kept".to_owned(),
            "git failed, Herdr gave no folder".to_owned(),
        )
    );
    assert_eq!(rows[2].0, "demo-kb-003-impl");
    assert_eq!(rows[2].1, "kept");
    assert!(rows[2].2.starts_with("git failed, "), "{rows:?}");
    assert_eq!(
        rows[3],
        (
            "notes".to_owned(),
            "kept".to_owned(),
            format!("unsaved files in {}", dirty_worktree.display()),
        )
    );
}

/// The approval tool never runs a pending request four hours after its last
/// change. Counting such a file as open kept its session at "approval
/// waits" for good, so the hub told the user an approval waited that
/// could no longer be given.
#[test]
fn run_status_ignores_expired_pending_request() {
    let mut test_tools = TestTools::new();
    // A folder outside any repository, where git finds nothing to keep.
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![Agent {
        folders: vec![plain_folder],
        ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
    }];
    test_tools.cards.stages = [("DEMO-KB-007".to_owned(), Stage::Done)].into();
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    let request = json!({
        "version": 1,
        "state": "pending",
        "pane_id": "w1:demo-kb-007-impl",
        "updated": (Timestamp::now() - SignedDuration::from_hours(5)).to_string(),
    });
    fs::write(requests.join("req1.json"), request.to_string()).unwrap();

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "demo-kb-007-impl".to_owned(),
            "to-close".to_owned(),
            "card done".to_owned(),
        )]
    );
}

/// A newer pdev can answer and run its request for four hours, and
/// this hub cannot read that file's state. Closing the session after
/// one hour would leave the user an approval whose session is gone.
#[test]
fn run_status_keeps_session_with_newer_request() {
    let mut test_tools = TestTools::new();
    // A folder outside any repository, where git finds nothing to keep.
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![Agent {
        folders: vec![plain_folder],
        ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
    }];
    test_tools.cards.stages = [("DEMO-KB-007".to_owned(), Stage::Done)].into();
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    let request = json!({
        "version": 2,
        "state": "pending",
        "pane_id": "w1:demo-kb-007-impl",
        "updated": (Timestamp::now() - SignedDuration::from_mins(90)).to_string(),
    });
    fs::write(requests.join("req1.json"), request.to_string()).unwrap();

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "demo-kb-007-impl".to_owned(),
            "kept".to_owned(),
            "request needs a newer hub".to_owned(),
        )]
    );
}

/// The hub runs clean when status shows a session `to-close`. A
/// finished session the user keeps in the desk must show as kept, with
/// the reason, or the hub would offer to close the user's own tab.
#[test]
fn run_status_shows_desk_session_as_kept() {
    let mut test_tools = TestTools::new();
    // A folder outside any repository, where git finds nothing to keep.
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![Agent {
        folders: vec![plain_folder],
        ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
    }];
    test_tools.herdr.workspaces = vec![Workspace {
        workspace_id: "w1".to_owned(),
        label: "desk".to_owned(),
    }];
    test_tools.cards.stages = [("DEMO-KB-007".to_owned(), Stage::Done)].into();

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "demo-kb-007-impl".to_owned(),
            "kept".to_owned(),
            "in your desk".to_owned(),
        )]
    );
}

/// The hub restarts the watch when status says `watch stopped`, and
/// starts `run_next` when it says `hub next stopped`. Reading one lock
/// for both once showed a running watch as stopped whenever no
/// `run_next` waited, so neither could be trusted.
#[test]
fn run_status_tells_watch_from_hub_next() {
    let test_tools = TestTools::new();
    let watch_folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&watch_folder).unwrap();
    let watch_lock = File::create(watch_folder.join("watch.lock")).unwrap();
    watch_lock.lock().unwrap();

    let status = read_status_json(&test_tools);

    assert_eq!(status["watch"], "running");
    assert_eq!(status["watcher"], "stopped");
}

/// A pick lets its work go on, so a worker whose card holds only a
/// pick must not be flagged as waiting on an open question. Flagged,
/// the row would tell the hub that the session waits on the user, when
/// no work waits for the answer.
#[test]
fn run_status_skips_pick_as_open_question() {
    let mut test_tools = TestTools::new();
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents = vec![Agent {
        folders: vec![plain_folder],
        ..make_agent("demo-kb-006-impl", AgentStatus::Idle)
    }];
    test_tools.cards.stages = [("DEMO-KB-006".to_owned(), Stage::InReview)].into();
    test_tools.cards.card_notes.insert(
        "DEMO-KB-006".to_owned(),
        CardNote {
            open_questions: vec![OpenItem {
                number: 1,
                asked: Some("2026-11-11".parse().unwrap()),
                text: "Which bucket?".to_owned(),
                lines: vec!["Pick: A".to_owned(), "- A. The old one".to_owned()],
            }],
            ..CardNote::default()
        },
    );

    let status = read_status_json(&test_tools);

    assert_eq!(
        list_rows(&status),
        [(
            "demo-kb-006-impl".to_owned(),
            "kept".to_owned(),
            "cannot reopen".to_owned()
        )]
    );
}

/// Every hub reads the away state from this line at its start, so a
/// successor goes on as away. A time from another day needs
/// its date, or a hub reads yesterday's start as today's. The time
/// shows in the zone of the hub's clock, not the offset the file
/// saved.
#[test]
fn run_status_first_line_names_away_state() {
    let cases = [
        (
            "next-day",
            "2026-12-15T08:00:00+00:00[+00:00]",
            "user away since 2026-12-14 17:51",
        ),
        (
            "other-zone",
            "2026-12-14T19:00:00+02:00[+02:00]",
            "user away since 19:51",
        ),
    ];

    for (case_name, clock, words) in cases {
        let test_tools = TestTools::new();
        test_tools.save_away_sample("away.json");

        let outcome = run_status(
            &test_tools.tools(),
            &test_tools.run(),
            false,
            &make_time(clock),
        )
        .unwrap();

        assert_eq!(
            outcome.lines[0],
            format!("hub - -, {words}, watch stopped, hub next stopped"),
            "{case_name}"
        );
    }
}

/// A damaged `away.json` ends away for every reader. Until the next
/// `hub away`, only this problem line tells anyone why the hub now
/// counts the user as here.
#[test]
fn run_status_reports_unreadable_away_as_here() {
    let test_tools = TestTools::new();
    fs::write(test_tools.state_folder().join("away.json"), "{").unwrap();

    let outcome = run_status(
        &test_tools.tools(),
        &test_tools.run(),
        false,
        &make_time_1830(),
    )
    .unwrap();

    assert!(
        outcome.lines[0].contains(", user here,"),
        "{}",
        outcome.lines[0]
    );
    let problem = "away: away.json could not be read, so the user counts as here: ";
    assert!(
        outcome.lines.iter().any(|line| line.starts_with(problem)),
        "{:?}",
        outcome.lines
    );
}

/// The pde-away plugin for OpenCode tells each session that the user
/// is away, and saves that away period's start time in
/// `away-shown.json`. This problem line is the only sign that the
/// plugin stopped doing so. `hub status` must not print the line when
/// the plugin is not installed, which leaves no such file, or in the
/// first ten minutes away.
#[test]
fn run_status_reports_missing_away_line() {
    let older = r#"{"since": "2026-12-13T12:10:00+00:00"}"#;
    let same = r#"{"since": "2026-12-14T17:51:00+00:00"}"#;
    let cases = [
        ("older-since", Some(older), "18:02", true),
        ("same-since", Some(same), "18:02", false),
        ("no-file", None, "18:02", false),
        ("nine-minutes", Some(older), "18:00", false),
    ];

    for (case_name, shown, clock, reported) in cases {
        let test_tools = TestTools::new();
        test_tools.save_away_sample("away.json");
        if let Some(text) = shown {
            fs::write(test_tools.state_folder().join("away-shown.json"), text).unwrap();
        }
        let now = make_time(&format!("2026-12-14T{clock}:00+00:00[+00:00]"));

        let outcome = run_status(&test_tools.tools(), &test_tools.run(), false, &now).unwrap();

        let problem =
            "away: no OpenCode session got the away line for 17:51; check the pde-away plugin";
        assert_eq!(
            outcome.lines.iter().any(|line| line == problem),
            reported,
            "{case_name}: {:?}",
            outcome.lines
        );
    }
}
