//! Tests of `hub park`.

use std::fs;

use hub::external::cards::{CardNote, LoggedSession, Stage};
use hub::external::herdr::{Agent, AgentStatus};
use hub::sessions::closing::run_park;
use hub::shared::{HubError, Outcome};
use serde_json::Value;

use crate::commands::sessions::{WORKER, read_notes, read_parked_record};
use crate::common::{TestTools, make_agent, make_time, read_events, write_opencode_times};
use crate::sessions::add_finished_worker;

/// Adds WORKER idle on card DEMO-KB-007 in review with its report read,
/// so it can be parked. Herdr shows `session_id`, and the card's Log
/// lists each `(agent name, session ID)` in `logged`, oldest first.
fn add_parkable_worker(test_tools: &mut TestTools, session_id: &str, logged: &[(&str, &str)]) {
    let folder = test_tools.path().to_owned();
    test_tools.herdr.agents.push(Agent {
        session_id: Some(session_id.to_owned()),
        folders: vec![folder],
        ..make_agent(WORKER, AgentStatus::Idle)
    });
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::InReview);
    let logged_sessions = logged
        .iter()
        .map(|(name, session_id)| LoggedSession {
            name: (*name).to_owned(),
            session_id: (*session_id).to_owned(),
        })
        .collect();
    let note = CardNote {
        logged_sessions,
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), note);
    let archive = format!("report-{WORKER}.2214.read");
    fs::write(test_tools.run_path().join(archive), "PR opened.\n").unwrap();
}

/// Runs `hub park WORKER` at `22:14` and returns WORKER's parked record.
fn park_and_read_record(test_tools: &TestTools) -> Value {
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_park(
        &test_tools.tools(),
        &test_tools.run(),
        &WORKER.parse().unwrap(),
        &now,
    )
    .unwrap();
    let path = test_tools
        .state_folder()
        .join(format!("hub/parked/{WORKER}.json"));
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The record and the `parked` event must name the session the card Log
/// lists for the worker, not the nested `opencode run` Herdr shows, or a
/// reopen resumes the nested run.
#[test]
fn run_park_saves_launched_session() {
    let mut test_tools = TestTools::new();
    add_parkable_worker(&mut test_tools, "ses_herdr", &[(WORKER, "ses_launched")]);
    // `ses_launched` spans the start of Herdr's nested session.
    let opencode = test_tools.build_opencode_path();
    write_opencode_times(&opencode, "ses_launched", 1_000, 9_000);
    write_opencode_times(&opencode, "ses_herdr", 5_000, 8_000);

    let record = park_and_read_record(&test_tools);

    assert_eq!(record["session_id"], "ses_launched");
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.last().unwrap()["session"], "ses_launched");
}

/// A session of another agent, an old one of the same name, or a nested
/// run an earlier park linked must not replace Herdr's, or a reopen
/// resumes another agent's or an ended session.
#[test]
fn run_park_keeps_herdr_session_without_match() {
    // Herdr's session `ses_herdr` began at 5000. `ses_launched` spans that
    // start, `ses_old` ended before it and `ses_late` began after it.
    let cases = [
        ("other-name", "demo-kb-007-plan", "ses_launched"),
        ("reused-name", WORKER, "ses_old"),
        ("relinked-nested", WORKER, "ses_late"),
    ];

    for (case, logged_name, logged_session) in cases {
        let mut test_tools = TestTools::new();
        add_parkable_worker(
            &mut test_tools,
            "ses_herdr",
            &[(logged_name, logged_session)],
        );
        let opencode = test_tools.build_opencode_path();
        write_opencode_times(&opencode, "ses_launched", 1_000, 9_000);
        write_opencode_times(&opencode, "ses_old", 500, 3_000);
        write_opencode_times(&opencode, "ses_late", 6_000, 9_000);
        write_opencode_times(&opencode, "ses_herdr", 5_000, 8_000);

        let record = park_and_read_record(&test_tools);

        assert_eq!(record["session_id"], "ses_herdr", "{case}");
        let events = read_events(&test_tools.run_path());
        assert_eq!(events.last().unwrap()["session"], "ses_herdr", "{case}");
    }
}

/// Runs `run_park` for NAME at `22:14`.
fn park(test_tools: &TestTools, name: &str) -> Result<Outcome, HubError> {
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_park(
        &test_tools.tools(),
        &test_tools.run(),
        &name.parse().unwrap(),
        &now,
    )
}

/// A parked session can reopen only from its record, and a person
/// finds it again from the card. The record must name the session,
/// card and workspace, the card must list the session, and only then
/// may the tab close.
#[test]
fn run_park_records_session_then_closes_tab() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );

    let outcome = park(&test_tools, "demo-kb-007-impl").unwrap();

    assert_eq!(outcome.lines, ["parked demo-kb-007-impl on DEMO-KB-007"]);
    let record = read_parked_record(&test_tools, "demo-kb-007-impl").unwrap();
    assert_eq!(record["session_id"], "ses_demo-kb-007-impl");
    assert_eq!(record["card"], "DEMO-KB-007");
    assert_eq!(
        *test_tools.cards.links.borrow(),
        [("DEMO-KB-007".to_owned(), "demo-kb-007-impl".to_owned())]
    );
    assert_eq!(
        *test_tools.cards.notes.borrow(),
        [(
            "DEMO-KB-007".to_owned(),
            "parked demo-kb-007-impl".to_owned()
        )]
    );
    assert_eq!(
        *test_tools.herdr.closed_tabs.borrow(),
        ["w1:t-demo-kb-007-impl"]
    );
    assert!(
        read_notes(&test_tools.run_path())
            .contains("- 2214 parked demo-kb-007-impl (DEMO-KB-007 in-review)\n")
    );
    assert_eq!(
        read_events(&test_tools.run_path()).last().unwrap()["event"],
        "parked"
    );
}

/// `run_park` on a worker still in its turn must refuse and change
/// nothing. A park there closes the tab and cuts the turn off.
#[test]
fn run_park_refuses_session_still_working() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    test_tools.herdr.agents[0].status = AgentStatus::Working;

    let error = park(&test_tools, "demo-kb-007-impl").unwrap_err();

    assert_eq!(error.to_string(), "demo-kb-007-impl stays: working");
    assert_eq!(read_parked_record(&test_tools, "demo-kb-007-impl"), None);
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A `Cards::link_session` failure after the record is written must
/// leave both the record and the open tab. Closing the tab first, or
/// deleting the record, loses the session ID of work that needs the
/// user's review.
#[test]
fn run_park_failure_keeps_record_and_tab() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    test_tools.cards.link_error = Some("card: vault is read-only".to_owned());

    let error = park(&test_tools, "demo-kb-007-impl").unwrap_err();

    assert!(matches!(error, HubError::Card(_)), "{error:?}");
    assert!(read_parked_record(&test_tools, "demo-kb-007-impl").is_some());
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// `run_park` closes the session's whole tab. Another agent or a busy
/// shell in that tab must keep it open, as in the tidy pass, or the
/// hub parking one worker kills the other's turn.
#[test]
fn run_park_keeps_tab_with_other_pane() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    test_tools.herdr.agents.push(Agent {
        tab_id: "w1:t-demo-kb-007-impl".to_owned(),
        ..make_agent("docs-fix", AgentStatus::Working)
    });

    let error = park(&test_tools, "demo-kb-007-impl").unwrap_err();

    assert_eq!(
        error.to_string(),
        "demo-kb-007-impl stays: its tab holds other work"
    );
    assert_eq!(read_parked_record(&test_tools, "demo-kb-007-impl"), None);
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
}

/// A message can come in while `Cards::link_session` runs on the
/// network drive. The park must check again after the link and keep
/// the tab, or the message waits for a closed session. The record
/// stays for the next pass, which deletes it while the session is
/// running. The card's Log must not say the session parked.
#[test]
fn run_park_keeps_tab_messaged_during_link() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    let sends = test_tools.run_path().join("sends");
    test_tools.cards.on_link = Some(Box::new(move || {
        fs::create_dir_all(&sends).unwrap();
        let held = sends.join("demo-kb-007-impl.20261111-221400.1.held");
        fs::write(held, "{}").unwrap();
    }));

    let error = park(&test_tools, "demo-kb-007-impl").unwrap_err();

    assert_eq!(error.to_string(), "demo-kb-007-impl stays: hub");
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
    assert!(read_parked_record(&test_tools, "demo-kb-007-impl").is_some());
    assert!(test_tools.cards.notes.borrow().is_empty());
}
