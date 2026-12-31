//! Tests of the work in `src/decisions/waits.rs`.

use std::fs;

use hub::decisions::waits::{MarkChanges, sync_marks};
use hub::external::cards::{CardNote, OpenItem, Stage};
use hub::external::herdr::{Agent, AgentStatus, HerdrCode};
use serde_json::{Value, json};

use crate::common::{
    TestTools, make_agent, make_refusal, make_time_1830, read_migrated, read_saved_waits,
};

/// The text of a flag wait that `write_waits_file` saves.
const SAVED_TEXT: &str = "needs the API key";

/// The text of the wait the first pass saves for an old mark.
const OLD_MARK_TEXT: &str = "flagged before 1.0, no reason saved";

/// An agent named `name` in `status`, flagged by hand, whose row
/// shows "needs you".
fn make_marked_agent(name: &str, status: AgentStatus) -> Agent {
    Agent {
        marked: true,
        marked_on_idle_or_done: true,
        ..make_agent(name, status)
    }
}

/// An agent named `name` at work, flagged while it was idle. Its row
/// shows no mark now and shows one again when it goes idle.
fn make_working_marked_agent(name: &str) -> Agent {
    Agent {
        marked_on_idle_or_done: true,
        ..make_agent(name, AgentStatus::Working)
    }
}

/// Writes `session-waits.json` with a flag wait for each of
/// `sessions`, and with `migrated` as given.
fn write_waits_file(test_tools: &TestTools, migrated: bool, sessions: &[&str]) {
    let waits: Vec<Value> = sessions
        .iter()
        .map(|session| {
            json!({
                "id": format!("flag:{session}"),
                "kind": "flag",
                "session": session,
                "pane_id": format!("w1:{session}"),
                "text": SAVED_TEXT,
                "asked_at": "2026-12-14T18:00:00Z",
                "by": "kanban-hub-7",
                "run": null,
                "gone": false,
            })
        })
        .collect();
    let file = json!({"migrated": migrated, "next_id": 1, "waits": waits});
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("session-waits.json"), file.to_string()).unwrap();
}

/// Writes `session-waits.json` with one question that `session`
/// asked, before any first pass ran.
fn write_question_file(test_tools: &TestTools, session: &str) {
    let question = json!({
        "id": "sq:1",
        "kind": "question",
        "session": session,
        "pane_id": format!("w1:{session}"),
        "text": "Which way?",
        "question": "## Which way?\n",
        "asked_at": "2026-12-14T18:00:00Z",
        "by": session,
        "run": null,
        "gone": false,
    });
    let file = json!({"migrated": false, "next_id": 2, "waits": [question]});
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("session-waits.json"), file.to_string()).unwrap();
}

/// Returns each saved wait as its session and its text, in file order.
fn list_saved_texts(test_tools: &TestTools) -> Vec<(String, String)> {
    read_saved_waits(test_tools.state_folder())
        .iter()
        .map(|wait| {
            let session = wait["session"].as_str().unwrap().to_owned();
            let text = wait["text"].as_str().unwrap().to_owned();
            (session, text)
        })
        .collect()
}

/// Gives the session with the ID `session_id` the card `DEMO-KB-001`
/// with one open question. A card lists its sessions by ID.
fn add_asking_card(test_tools: &mut TestTools, session_id: &str) {
    let key = "DEMO-KB-001";
    test_tools
        .cards
        .stages
        .insert(key.to_owned(), Stage::Active);
    let item = OpenItem {
        number: 1,
        asked: None,
        text: "Deploy".to_owned(),
        lines: vec!["- A. Yes.".to_owned(), "- B. No.".to_owned()],
    };
    let note = CardNote {
        project: "Demo".to_owned(),
        sessions: vec![session_id.to_owned()],
        open_questions: vec![item],
        ..CardNote::default()
    };
    test_tools.cards.card_notes.insert(key.to_owned(), note);
}

/// Runs one pass on the agents Herdr lists, at 18:30.
fn run_pass(test_tools: &TestTools) -> Result<MarkChanges, hub::shared::HubError> {
    let now = make_time_1830().timestamp();
    sync_marks(&test_tools.tools(), &test_tools.herdr.agents, now)
}

/// The mark is how the user finds a pane to go to. A blocked pane is
/// marked on blocked alone, so the mark ends when it works again, and
/// a pane with no wait gets none.
#[test]
fn sync_marks_marks_only_waiting_panes() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("build-fix", AgentStatus::Blocked),
        make_agent("docs-fix", AgentStatus::Idle),
        make_agent("lint-fix", AgentStatus::Idle),
    ];
    write_waits_file(&test_tools, true, &["docs-fix"]);

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes.marked, ["build-fix", "docs-fix"]);
    assert_eq!(
        *test_tools.herdr.marks.borrow(),
        [
            ("w1:build-fix".to_owned(), vec![AgentStatus::Blocked]),
            (
                "w1:docs-fix".to_owned(),
                vec![AgentStatus::Idle, AgentStatus::Done]
            ),
        ]
    );
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// A mark with no wait behind it sends the user to a pane that needs
/// nothing, also when the pane works now and would show it once idle.
/// The pane whose wait is saved keeps its mark.
#[test]
fn sync_marks_clears_mark_without_wait() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_marked_agent("docs-fix", AgentStatus::Idle),
        make_marked_agent("lint-fix", AgentStatus::Idle),
        make_working_marked_agent("api-fix"),
    ];
    write_waits_file(&test_tools, true, &["docs-fix"]);

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes.cleared, ["lint-fix", "api-fix"]);
    assert_eq!(
        *test_tools.herdr.cleared.borrow(),
        ["w1:lint-fix", "w1:api-fix"]
    );
    assert_eq!(list_saved_texts(&test_tools).len(), 1);
}

/// Clearing a hub's row would remove its "hub busy" and "hub free"
/// labels and its count. Neither a hub by its name nor a hub a run
/// names loses a stale mark or gets one, also when it is blocked or
/// has a saved wait.
#[test]
fn sync_marks_leaves_hub_rows_alone() {
    let mut test_tools = TestTools::new();
    test_tools.write_kanban_run("notes");
    test_tools.herdr.agents = vec![
        make_marked_agent("kanban-hub-7", AgentStatus::Idle),
        make_marked_agent("notes", AgentStatus::Idle),
        make_agent("auto-hub-3", AgentStatus::Blocked),
        make_agent("front-hub-2", AgentStatus::Idle),
    ];
    write_waits_file(&test_tools, true, &["front-hub-2"]);

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes, MarkChanges::default());
    assert!(test_tools.herdr.marks.borrow().is_empty());
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// A hub session flagged before the update keeps its mark, since no
/// pass changes its row. Without a saved wait it would show "needs
/// you" with nothing behind it in the wait list.
#[test]
fn sync_marks_saves_wait_for_marked_hub() {
    let mut test_tools = TestTools::new();
    test_tools.write_kanban_run("notes");
    test_tools.herdr.agents = vec![
        make_marked_agent("kanban-hub-7", AgentStatus::Idle),
        make_marked_agent("notes", AgentStatus::Idle),
    ];

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes.migrated, ["kanban-hub-7", "notes"]);
    assert_eq!(
        list_saved_texts(&test_tools),
        [
            ("kanban-hub-7".to_owned(), OLD_MARK_TEXT.to_owned()),
            ("notes".to_owned(), OLD_MARK_TEXT.to_owned()),
        ]
    );
    assert!(test_tools.herdr.marks.borrow().is_empty());
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// A wait ends only when the user answers it or a hub ends it with a
/// reason. A session that is gone keeps its record, pass after pass,
/// so its wait stays in the list.
#[test]
fn sync_marks_keeps_gone_sessions_records() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    write_waits_file(&test_tools, true, &["docs-fix", "old-fix"]);

    let first = run_pass(&test_tools).unwrap();
    let second = run_pass(&test_tools).unwrap();

    assert_eq!(first.gone, ["flag:old-fix"]);
    assert!(second.gone.is_empty());
    let saved = read_saved_waits(test_tools.state_folder());
    let gone: Vec<(&str, bool)> = saved
        .iter()
        .map(|wait| {
            (
                wait["id"].as_str().unwrap(),
                wait["gone"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(gone, [("flag:docs-fix", false), ("flag:old-fix", true)]);
}

/// A pass that fails on a mark call writes no `gone` value and
/// reports the failure. The record stays as it was, and the next
/// pass writes the value.
#[test]
fn sync_marks_keeps_gone_when_mark_fails() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_marked_agent("lint-fix", AgentStatus::Idle)];
    write_waits_file(&test_tools, true, &["old-fix"]);
    let refusal = make_refusal(HerdrCode::AgentNotFound);
    test_tools.herdr.fail_next("clear_marks", refusal);

    let result = run_pass(&test_tools);

    assert!(result.is_err());
    let saved = read_saved_waits(test_tools.state_folder());
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0]["gone"], false);
}

/// The update must lose no mark the user set before waits were
/// saved. Each becomes a wait, the file says the pass ran, no mark is
/// cleared, and the record already there stays.
#[test]
fn sync_marks_saves_wait_per_old_mark() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_marked_agent("docs-fix", AgentStatus::Idle),
        make_marked_agent("api-fix", AgentStatus::Done),
    ];
    write_waits_file(&test_tools, false, &["old-fix"]);

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes.migrated, ["docs-fix", "api-fix"]);
    assert_eq!(
        list_saved_texts(&test_tools),
        [
            ("old-fix".to_owned(), SAVED_TEXT.to_owned()),
            ("docs-fix".to_owned(), OLD_MARK_TEXT.to_owned()),
            ("api-fix".to_owned(), OLD_MARK_TEXT.to_owned()),
        ]
    );
    assert!(read_migrated(&test_tools));
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// A flagged session that works during the update shows no mark
/// then, so a pass that read only the shown mark would save it no
/// wait and clear its mark later. It gets its wait like any other.
#[test]
fn sync_marks_saves_wait_for_working_session() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_working_marked_agent("docs-fix")];

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes.migrated, ["docs-fix"]);
    assert_eq!(
        list_saved_texts(&test_tools),
        [("docs-fix".to_owned(), OLD_MARK_TEXT.to_owned())]
    );
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// A session flagged by hand can also have asked a question before
/// the update. Its mark still gets a wait, or the answer to the
/// question would clear the mark with nothing saved.
#[test]
fn sync_marks_saves_wait_beside_session_question() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_marked_agent("docs-fix", AgentStatus::Idle)];
    write_question_file(&test_tools, "docs-fix");

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes.migrated, ["docs-fix"]);
    let saved = list_saved_texts(&test_tools);
    assert!(saved.contains(&("docs-fix".to_owned(), OLD_MARK_TEXT.to_owned())));
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// A pane on another machine has no wait in this PC's file, and its
/// mark is the one `hub flag --machine` set. A pass that cleared it,
/// or saved it a wait here, would lose a flag the user still needs.
#[test]
fn sync_marks_leaves_other_machines_pane_alone() {
    let mut test_tools = TestTools::new();
    let remote = Agent {
        machine: Some("laptop".to_owned()),
        ..make_marked_agent("docs-fix", AgentStatus::Idle)
    };
    test_tools.herdr.agents = vec![remote];

    let changes = run_pass(&test_tools).unwrap();

    assert!(changes.migrated.is_empty());
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// A session flagged before the update can be blocked during the
/// first pass. Its mark on idle is still a flag set by hand, so it
/// gets its wait, or the flag would be lost once it goes idle.
#[test]
fn sync_marks_saves_wait_for_blocked_session() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![Agent {
        marked_on_idle_or_done: true,
        ..make_agent("docs-fix", AgentStatus::Blocked)
    }];

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes.migrated, ["docs-fix"]);
    assert_eq!(
        list_saved_texts(&test_tools),
        [("docs-fix".to_owned(), OLD_MARK_TEXT.to_owned())]
    );
}

/// The first pass reads the cards to tell an old mark from a card's
/// question. When they cannot be read it must not guess, so it saves
/// nothing, clears no mark and stays a first pass for the next try.
#[test]
fn sync_marks_changes_nothing_when_cards_fail() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_marked_agent("docs-fix", AgentStatus::Idle)];
    write_waits_file(&test_tools, false, &["old-fix"]);
    test_tools.cards.read_error = Some("card: no default vault".to_owned());

    let result = run_pass(&test_tools);

    assert!(result.is_err());
    assert!(!read_migrated(&test_tools));
    assert!(test_tools.herdr.cleared.borrow().is_empty());
    assert_eq!(
        list_saved_texts(&test_tools),
        [("old-fix".to_owned(), SAVED_TEXT.to_owned())]
    );
}

/// A `session-waits.json` that cannot be read may hold waits this
/// pass cannot see. The pass stops there, or it would clear the marks
/// of those waits and write a new file over the damaged one.
#[test]
fn sync_marks_changes_nothing_when_file_unreadable() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_marked_agent("lint-fix", AgentStatus::Idle)];
    let damaged = "{\"waits\": [";
    let folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("session-waits.json");
    fs::write(&path, damaged).unwrap();

    let result = run_pass(&test_tools);

    assert!(result.is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
    assert!(test_tools.herdr.cleared.borrow().is_empty());
    assert!(test_tools.herdr.marks.borrow().is_empty());
}

/// When the first pass cannot save its waits, clearing a mark would
/// lose it for good. Here the wait log cannot be written, so nothing
/// is cleared and the next pass is a first pass again.
#[test]
fn sync_marks_clears_nothing_when_write_fails() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_marked_agent("docs-fix", AgentStatus::Idle),
        Agent {
            session_id: Some("ses_card_fix".to_owned()),
            ..make_marked_agent("card-fix", AgentStatus::Idle)
        },
    ];
    add_asking_card(&mut test_tools, "ses_card_fix");
    let log = test_tools
        .state_folder()
        .join("hub/session-waits-log.jsonl");
    fs::create_dir_all(log).unwrap();

    let result = run_pass(&test_tools);

    assert!(result.is_err());
    assert!(test_tools.herdr.cleared.borrow().is_empty());
    assert!(!read_migrated(&test_tools));
}

/// A pane that already is a wait needs no second one. A pane with a
/// record, a pane marked on blocked alone and a pane whose card asks
/// a question get no `flagged before 1.0` wait.
#[test]
fn sync_marks_first_pass_skips_real_waits() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_marked_agent("docs-fix", AgentStatus::Idle),
        // Marked on blocked alone, as the watcher marks a blocked pane.
        Agent {
            marked: true,
            ..make_agent("build-fix", AgentStatus::Blocked)
        },
        Agent {
            session_id: Some("ses_card_fix".to_owned()),
            ..make_marked_agent("card-fix", AgentStatus::Idle)
        },
    ];
    add_asking_card(&mut test_tools, "ses_card_fix");
    write_waits_file(&test_tools, false, &["docs-fix"]);

    let changes = run_pass(&test_tools).unwrap();

    assert!(changes.migrated.is_empty());
    assert_eq!(
        list_saved_texts(&test_tools),
        [("docs-fix".to_owned(), SAVED_TEXT.to_owned())]
    );
    assert!(read_migrated(&test_tools));
}

/// A card lists its sessions by ID, never by name. A first pass that
/// looked for the pane's name would save a second wait for a pane
/// whose card already asks a question. A pane with no session ID is
/// on no card, so it keeps its wait.
#[test]
fn sync_marks_finds_card_by_session_id() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        Agent {
            session_id: Some("ses_card_fix".to_owned()),
            ..make_marked_agent("card-fix", AgentStatus::Idle)
        },
        make_marked_agent("docs-fix", AgentStatus::Idle),
    ];
    add_asking_card(&mut test_tools, "ses_card_fix");

    let changes = run_pass(&test_tools).unwrap();

    assert_eq!(changes.migrated, ["docs-fix"]);
    assert_eq!(
        list_saved_texts(&test_tools),
        [("docs-fix".to_owned(), OLD_MARK_TEXT.to_owned())]
    );
}

/// After the first pass, a mark with no wait is a stale mark. A
/// second pass that saved a wait for it would bring back the marks
/// that never clear.
#[test]
fn sync_marks_first_pass_runs_once() {
    let mut test_tools = TestTools::new();
    run_pass(&test_tools).unwrap();
    test_tools.herdr.agents = vec![make_marked_agent("docs-fix", AgentStatus::Idle)];

    let changes = run_pass(&test_tools).unwrap();

    assert!(changes.migrated.is_empty());
    assert!(list_saved_texts(&test_tools).is_empty());
    assert_eq!(*test_tools.herdr.cleared.borrow(), ["w1:docs-fix"]);
}
