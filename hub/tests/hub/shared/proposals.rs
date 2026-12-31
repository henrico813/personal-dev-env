//! Tests of the proposal store in `src/shared/proposals.rs`.

use std::fs;

use hub::shared::proposals::{Proposal, ProposalKind, ProposalState, ProposalStore};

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
        made_card: None,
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
