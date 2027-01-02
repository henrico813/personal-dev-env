//! Tests of the proposal store in `src/shared/proposals.rs`.

use std::fs;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use hub::shared::proposals::{FollowUp, Proposal, ProposalKind, ProposalState, ProposalStore};

use crate::common::TempFolder;

/// A waiting refinement of the draft `DEMO-KB-001`.
fn make_refinement(id: &str) -> Proposal {
    Proposal {
        id: id.to_owned(),
        kind: ProposalKind::Refinement,
        state: ProposalState::Waiting,
        card: Some("DEMO-KB-001".parse().unwrap()),
        content_sha256: Some("ab12".to_owned()),
        title: "Retry failed uploads".to_owned(),
        context: "Uploads fail on a slow link.".to_owned(),
        acceptance_criteria: vec!["A failed upload retries.".to_owned()],
        checks: vec!["cargo test".to_owned()],
        evidence: vec!["src/upload.rs:12".to_owned()],
        goals_sha256: "cd34".to_owned(),
        project: "Demo".to_owned(),
        created_at: "2026-12-24T03:10:00Z".parse().unwrap(),
    }
}

/// The user decides a proposal days after a run saved it. A field
/// lost between `save` and `list` would put other text on the card
/// than the user accepted, and a file `remove` left would keep
/// counting toward the limit of waiting proposals.
#[test]
fn proposal_store_lists_saved_until_removed() {
    let folder = TempFolder::new();
    let store = ProposalStore::new(folder.path());
    let first = make_refinement("0a");
    let second = Proposal {
        kind: ProposalKind::NewCard,
        card: None,
        content_sha256: None,
        ..make_refinement("0b")
    };

    let _lock = store.lock().unwrap();
    store.save(&second).unwrap();
    store.save(&first).unwrap();
    let saved = store.list().unwrap();
    store.remove("0a").unwrap();
    let left = store.list().unwrap();

    assert_eq!(saved, [first, second.clone()]);
    assert_eq!(left, [second]);
    assert!(folder.path().join("hub/proposals/0b.json").is_file());
}

/// The groomer must never suggest again what the user turned down.
/// A decline line read wrong, or a first run that fails when the file
/// is missing, breaks that.
#[test]
fn proposal_store_reads_declines_file_lines() {
    let folder = TempFolder::new();
    let store = ProposalStore::new(folder.path());

    let before_any = store.read_declines().unwrap();
    fs::create_dir_all(folder.path().join("hub")).unwrap();
    fs::write(
        folder.path().join("hub/declines.jsonl"),
        concat!(
            r#"{"card": "DEMO-KB-001", "title": "Retry failed uploads", "content_sha256": "ab12", "goals_sha256": "cd34", "reason": "too wide", "at": "2026-12-24T03:10:00Z"}"#,
            "\n",
            r#"{"title": "Add a dark theme", "goals_sha256": "cd34", "reason": "not now", "at": "2026-12-25T03:10:00Z"}"#,
            "\n",
        ),
    )
    .unwrap();
    let declines = store.read_declines().unwrap();

    assert!(before_any.is_empty());
    assert_eq!(declines.len(), 2);
    assert_eq!(declines[0].card, Some("DEMO-KB-001".parse().unwrap()));
    assert_eq!(declines[0].content_sha256.as_deref(), Some("ab12"));
    assert_eq!(declines[1].card, None);
    assert_eq!(declines[1].title, "Add a dark theme");
    assert_eq!(declines[1].reason, "not now");
}

/// A note about the file `file_ref` that a session of the card
/// `DEMO-7`, of the project `Demo`, reported at `at`.
fn make_follow_up(file_ref: &str, at: &str) -> FollowUp {
    FollowUp::new(
        "Demo",
        Some("DEMO-7".parse().unwrap()),
        file_ref,
        "The old flag is unused.",
        at.parse().unwrap(),
    )
}

/// A worker sends its report again after a failure. The same note
/// must stay one line, and must not come back as unconsumed once a
/// groom run consumed it, or the groomer suggests the same card twice.
#[test]
fn save_follow_ups_adds_each_note_once() {
    let folder = TempFolder::new();
    let store = ProposalStore::new(folder.path());
    let first = make_follow_up("src/cli.rs", "2026-12-24T03:10:00Z");
    let sent_again = make_follow_up("src/cli.rs", "2026-12-25T03:10:00Z");
    let other = make_follow_up("src/upload.rs", "2026-12-25T03:10:00Z");

    store.save_follow_ups(std::slice::from_ref(&first)).unwrap();
    store
        .save_follow_ups(&[sent_again.clone(), other.clone()])
        .unwrap();
    let unconsumed = store.list_unconsumed_follow_ups("Demo").unwrap();
    store
        .mark_follow_ups_consumed(std::slice::from_ref(&first.id))
        .unwrap();
    store.save_follow_ups(&[sent_again]).unwrap();
    let unconsumed_after_mark = store.list_unconsumed_follow_ups("Demo").unwrap();

    assert_eq!(unconsumed, [first, other.clone()]);
    assert_eq!(unconsumed_after_mark, [other]);
}

/// A report must not wait for a groom run's save, which holds the
/// proposal lock, so saving a note takes only the lock of the notes
/// file.
#[test]
fn save_follow_ups_ignores_the_proposal_lock() {
    let folder = TempFolder::new();
    let store = ProposalStore::new(folder.path());
    let _proposal_lock = store.lock().unwrap();
    let state_folder = folder.path().to_owned();
    let (sender, receiver) = mpsc::channel();

    // The save runs on its own thread, so a save that waits fails
    // this test instead of hanging the whole suite.
    thread::spawn(move || {
        let store = ProposalStore::new(&state_folder);
        let note = make_follow_up("src/cli.rs", "2026-12-24T03:10:00Z");
        let saved = store.save_follow_ups(&[note]);
        let _ = sender.send(saved.is_ok());
    });
    let saved = receiver.recv_timeout(Duration::from_secs(5));

    assert_eq!(saved, Ok(true));
}

/// A `follow-ups.jsonl` whose first note is followed by a line that a
/// crash cut short, such as `{"id": "9f", "project": "Dem`.
fn write_notes_file_with_cut_line(folder: &TempFolder, store: &ProposalStore) -> String {
    let first = make_follow_up("src/cli.rs", "2026-12-24T03:10:00Z");
    store.save_follow_ups(&[first]).unwrap();
    let file = folder.path().join("hub/follow-ups.jsonl");
    let cut_line = r#"{"id": "9f", "project": "Dem"#;
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{text}{cut_line}\n")).unwrap();
    cut_line.to_owned()
}

/// A line a crash cut short must not stop every report from saving a
/// note, and a rewrite that dropped it would lose what a person could
/// still recover.
#[test]
fn save_follow_ups_keeps_unreadable_line() {
    let folder = TempFolder::new();
    let store = ProposalStore::new(folder.path());
    let cut_line = write_notes_file_with_cut_line(&folder, &store);
    let second = make_follow_up("src/upload.rs", "2026-12-25T03:10:00Z");

    store.save_follow_ups(&[second]).unwrap();

    let text = fs::read_to_string(folder.path().join("hub/follow-ups.jsonl")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[1], cut_line);
}

/// A line a crash cut short must not stop every groom run, which
/// lists the notes before its groomer starts.
#[test]
fn list_unconsumed_follow_ups_skips_unreadable_line() {
    let folder = TempFolder::new();
    let store = ProposalStore::new(folder.path());
    write_notes_file_with_cut_line(&folder, &store);

    let unconsumed = store.list_unconsumed_follow_ups("Demo").unwrap();

    let first = make_follow_up("src/cli.rs", "2026-12-24T03:10:00Z");
    assert_eq!(unconsumed, [first]);
}
