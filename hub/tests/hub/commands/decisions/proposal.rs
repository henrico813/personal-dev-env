//! Tests of `hub proposal`.

use std::fs;

use hub::decisions::proposal_decisions::{
    accept_proposal, decline_proposal, edit_proposal, print_proposal_list,
};
use hub::external::cards::{CardNote, Stage};
use hub::external::herdr::AgentStatus;
use hub::shared::HubError;
use hub::shared::proposals::{
    Decline, Proposal, ProposalKind, ProposalState, ProposalStore, format_card_text,
};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::common::{TestTools, make_agent, make_opencode_session, read_wait_log};

/// The ID of the proposal each test saves.
const ID: &str = "0a1b";

/// The hash of the text of `DEMO-1` when the proposal was made.
const DRAFT_HASH: &str = "ab12";

/// What accept prints and logs when the card is no longer the draft
/// the groomer read.
const CARD_CHANGED: &str = "card changed since the proposal";

/// A waiting proposal for a new card in the project `Demo`.
fn make_new_card() -> Proposal {
    Proposal {
        id: ID.to_owned(),
        kind: ProposalKind::NewCard,
        state: ProposalState::Waiting,
        card: None,
        content_sha256: None,
        title: "Retry failed uploads".to_owned(),
        context: "An upload that fails is lost.".to_owned(),
        acceptance_criteria: vec!["A failed upload is tried again.".to_owned()],
        checks: vec!["cargo test".to_owned()],
        evidence: vec!["src/upload.rs:3".to_owned()],
        goals_sha256: "cd34".to_owned(),
        project: "Demo".to_owned(),
        made_card: None,
        created_at: "2026-12-24T03:10:00Z".parse().unwrap(),
    }
}

/// A waiting rewrite of the draft `DEMO-1`, made when the hash of
/// its text was `DRAFT_HASH`.
fn make_refinement() -> Proposal {
    Proposal {
        kind: ProposalKind::Refinement,
        card: Some("DEMO-1".parse().unwrap()),
        content_sha256: Some(DRAFT_HASH.to_owned()),
        ..make_new_card()
    }
}

/// The draft `DEMO-1` as the groomer read it, with the hash
/// `DRAFT_HASH`.
fn make_draft_note() -> CardNote {
    CardNote {
        title: "Uploads".to_owned(),
        content_sha256: DRAFT_HASH.to_owned(),
        stage: Some(Stage::Draft),
        context: "Uploads fail.".to_owned(),
        acceptance_criteria: "- [ ] Uploads work.".to_owned(),
        ..CardNote::default()
    }
}

/// Doubles with `proposal` in the store and the card `DEMO-1`, which
/// shows `note`.
fn make_tools_with_proposal(proposal: &Proposal, note: CardNote) -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .cards
        .card_notes
        .insert("DEMO-1".to_owned(), note);
    ProposalStore::new(test_tools.state_folder())
        .save(proposal)
        .unwrap();
    test_tools
}

/// The proposal `ID` as the store holds it now, or `None` once it is
/// removed.
fn find_saved_proposal(test_tools: &TestTools) -> Option<Proposal> {
    let store = ProposalStore::new(test_tools.state_folder());
    store.find(ID).unwrap()
}

/// The time each test runs its command, 03:10 on 2026-12-30.
fn make_now() -> Timestamp {
    "2026-12-30T03:10:00Z".parse().unwrap()
}

/// Runs `hub proposal accept` on the proposal `ID`, with `--to-todo`
/// when `to_todo`, and returns what it prints or its exit code and
/// refusal.
fn accept(test_tools: &TestTools, to_todo: bool) -> Result<Vec<String>, (u8, String)> {
    match accept_proposal(&test_tools.tools(), ID, to_todo, make_now()) {
        Ok(outcome) => Ok(outcome.lines),
        Err(error) => Err((error.exit_code(), error.to_string())),
    }
}

/// Writes `text` to a file the user edited and returns the result of
/// `hub proposal edit` on it.
fn edit_with_text(test_tools: &TestTools, text: &str) -> Result<(), HubError> {
    let file = test_tools.path().join("edited.md");
    fs::write(&file, text).unwrap();
    edit_proposal(&test_tools.tools(), ID, &file, make_now()).map(|_| ())
}

/// The user may edit a draft in Obsidian after the groomer read it.
/// An accept that wrote the proposal anyway would replace the user's
/// own words, so it must write nothing and mark the proposal stale.
#[test]
fn accept_proposal_refuses_edited_card() {
    let edited_note = CardNote {
        content_sha256: "ff00".to_owned(),
        ..make_draft_note()
    };
    let test_tools = make_tools_with_proposal(&make_refinement(), edited_note);

    let refusal = accept(&test_tools, false).unwrap_err();

    assert_eq!(refusal, (3, CARD_CHANGED.to_owned()));
    assert!(test_tools.cards.replaced_sections.borrow().is_empty());
    let saved = find_saved_proposal(&test_tools).unwrap();
    assert_eq!(saved.state, ProposalState::Stale);
}

/// A move to todo leaves a card's text and hash as they were, and a
/// worker may have started on it. Its criteria must not change under
/// that worker.
#[test]
fn accept_proposal_refuses_card_past_draft() {
    let todo_note = CardNote {
        stage: Some(Stage::Todo),
        ..make_draft_note()
    };
    let test_tools = make_tools_with_proposal(&make_refinement(), todo_note);

    let refusal = accept(&test_tools, false).unwrap_err();

    assert_eq!(refusal, (3, CARD_CHANGED.to_owned()));
    assert!(test_tools.cards.replaced_sections.borrow().is_empty());
}

/// The vault is on a network drive, so the card write can fail. The
/// proposal must still wait then, or the rewrite is lost.
#[test]
fn accept_proposal_keeps_file_when_write_fails() {
    let mut test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());
    test_tools.cards.write_error = Some("vault offline".to_owned());

    let failure = accept(&test_tools, false).unwrap_err();

    assert_eq!(failure.0, 1);
    assert_eq!(find_saved_proposal(&test_tools), Some(make_refinement()));
}

/// Todo means a worker may pick the card up. Only the user's choice
/// releases a rewritten draft, and that choice must not be dropped.
#[test]
fn accept_proposal_moves_rewritten_card_when_asked() {
    let cases = [
        (true, "DEMO-1 rewritten and moved to todo", vec!["DEMO-1"]),
        (false, "DEMO-1 rewritten and kept as a draft", vec![]),
    ];
    for (to_todo, printed, moved) in cases {
        let test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());

        let lines = accept(&test_tools, to_todo).unwrap();

        assert_eq!(lines, [printed], "--to-todo {to_todo}");
        assert_eq!(*test_tools.cards.todo_moves.borrow(), moved);
        let replaced = test_tools.cards.replaced_sections.borrow();
        assert_eq!(replaced.len(), 1);
        assert_eq!(replaced[0].0, "DEMO-1");
        assert!(
            replaced[0]
                .1
                .contains("- [ ] A failed upload is tried again.")
        );
        assert_eq!(find_saved_proposal(&test_tools), None);
    }
}

/// An accept that stopped after `card new` leaves the new key in the
/// proposal. Run again, it must only remove the file, or the user
/// gets the same card twice.
#[test]
fn accept_proposal_makes_new_card_once() {
    let made = Proposal {
        made_card: Some("DEMO-900".parse().unwrap()),
        ..make_new_card()
    };
    let test_tools = make_tools_with_proposal(&made, make_draft_note());

    let lines = accept(&test_tools, false).unwrap();

    assert_eq!(lines, ["DEMO-900 was already made; proposal removed"]);
    assert!(test_tools.cards.created_cards.borrow().is_empty());
    assert_eq!(find_saved_proposal(&test_tools), None);
}

/// A suggested new card goes into the vault as a draft of its own
/// project, with the text the user read in `/qg`. The wrong project
/// puts it in another project's folder.
#[test]
fn accept_proposal_makes_new_card_from_text() {
    let test_tools = make_tools_with_proposal(&make_new_card(), make_draft_note());

    let lines = accept(&test_tools, false).unwrap();

    assert_eq!(lines, ["DEMO-900 made as a draft"]);
    let made = [("Demo".to_owned(), format_card_text(&make_new_card()))];
    assert_eq!(*test_tools.cards.created_cards.borrow(), made);
    assert_eq!(find_saved_proposal(&test_tools), None);
}

/// Nobody has read a suggested new card as a card yet, so it must
/// not become ready for a worker in the step that makes it.
#[test]
fn accept_proposal_keeps_new_card_draft() {
    let test_tools = make_tools_with_proposal(&make_new_card(), make_draft_note());

    let refusal = accept(&test_tools, true).unwrap_err();

    assert_eq!(refusal.0, 3);
    assert!(test_tools.cards.created_cards.borrow().is_empty());
    assert_eq!(find_saved_proposal(&test_tools), Some(make_new_card()));
}

/// The wait log line comes after `card new` and before the proposal
/// is removed, so a full disk can stop an accept there. The rerun must
/// find the made key in the proposal, or the user gets the card twice.
#[test]
fn accept_proposal_rerun_makes_no_second_card() {
    let test_tools = make_tools_with_proposal(&make_new_card(), make_draft_note());
    let wait_log = test_tools
        .state_folder()
        .join("hub/session-waits-log.jsonl");
    fs::create_dir(&wait_log).unwrap();
    accept(&test_tools, false).unwrap_err();
    fs::remove_dir(&wait_log).unwrap();

    let lines = accept(&test_tools, false).unwrap();

    assert_eq!(lines, ["DEMO-900 was already made; proposal removed"]);
    assert_eq!(test_tools.cards.created_cards.borrow().len(), 1);
}

/// A proposal marked stale was refused once because its card changed.
/// A later accept must refuse it too, even when the card's hash
/// matches the proposal's again.
#[test]
fn accept_proposal_refuses_proposal_marked_stale() {
    let stale = Proposal {
        state: ProposalState::Stale,
        ..make_refinement()
    };
    let test_tools = make_tools_with_proposal(&stale, make_draft_note());

    let refusal = accept(&test_tools, false).unwrap_err();

    assert_eq!(refusal, (3, CARD_CHANGED.to_owned()));
    assert!(test_tools.cards.replaced_sections.borrow().is_empty());
}

/// `hub groom` holds the store's lock through its model call. A
/// decision must refuse at once then, or `/qg` hangs; a decision that
/// waits blocks this test until the run's timeout.
#[test]
fn accept_proposal_refuses_while_store_locked() {
    let test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());
    let _groom_lock = ProposalStore::new(test_tools.state_folder())
        .lock()
        .unwrap();

    let refusal = accept(&test_tools, false).unwrap_err();

    let busy = "hub groom is saving proposals; try again";
    assert_eq!(refusal, (3, busy.to_owned()));
    assert!(test_tools.cards.replaced_sections.borrow().is_empty());
    assert_eq!(find_saved_proposal(&test_tools), Some(make_refinement()));
}

/// Only the user may accept. The wait log is where a later review
/// finds a session that ran the command itself, and where the words
/// the accept replaced are kept.
#[test]
fn accept_proposal_logs_session_and_old_text() {
    let mut test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());
    let mut own_agent = make_agent("hub-1", AgentStatus::Working);
    own_agent.session_id = Some("ses_hub".to_owned());
    test_tools.herdr.agents.push(own_agent);
    test_tools.own_session = Some(make_opencode_session("ses_hub"));

    accept(&test_tools, false).unwrap();

    let log = read_wait_log(test_tools.state_folder());
    let line = log.last().unwrap();
    assert_eq!(line["event"], "accepted");
    assert_eq!(line["id"], "proposal:0a1b");
    assert_eq!(line["by"], "hub-1");
    assert_eq!(line["answer"], "draft");
    assert_eq!(
        line["old_text"],
        "## Context\nUploads fail.\n\n## Acceptance Criteria\n- [ ] Uploads work."
    );
}

/// An edit saves the user's Context, criteria and checks. The hashes
/// tie a proposal to the card text and goals the groomer read; an edit
/// that lost or changed one would let accept write over a changed
/// card, or let `hub groom` suggest a declined rewrite again. `/qg`
/// opens the text `format_card_text` writes, so that text must read
/// back as it was, and a `- [X]` tick must read as a tick.
#[test]
fn edit_proposal_replaces_text_and_keeps_hashes() {
    let edited = Proposal {
        context: "Uploads fail on a weak link.".to_owned(),
        acceptance_criteria: vec!["A failed upload is tried twice.".to_owned()],
        checks: vec!["cargo test upload".to_owned()],
        ..make_refinement()
    };
    let as_qg_opens_it = format_card_text(&edited);
    let cases = [
        ("as /qg opens it", as_qg_opens_it.clone()),
        ("capital tick", as_qg_opens_it.replace("- [ ] ", "- [X] ")),
    ];
    for (case, text) in cases {
        let test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());

        edit_with_text(&test_tools, &text).unwrap();

        assert_eq!(
            find_saved_proposal(&test_tools),
            Some(edited.clone()),
            "{case}"
        );
    }
}

/// The user's editor can save a file with a section cut out, with
/// words where hub has no place for them, or with a new title that
/// accept would not write to the card. Saved as it is, the accept would
/// empty the card's criteria, or the user's words would be lost.
#[test]
fn edit_proposal_refuses_file_it_cannot_keep() {
    let cases = [
        (
            "no criteria",
            "---\ntitle: Retry failed uploads\n---\n\n## Context\n\nUploads fail.\n",
        ),
        (
            "text above context",
            "---\ntitle: Retry failed uploads\n---\n\nAsk the uploads owner first.\n\n\
             ## Context\n\nUploads fail.\n\n\
             ## Acceptance Criteria\n\n- [ ] A failed upload is tried twice.\n",
        ),
        (
            "new title",
            "---\ntitle: Retry uploads\n---\n\n## Context\n\nUploads fail.\n\n\
             ## Acceptance Criteria\n\n- [ ] A failed upload is tried twice.\n",
        ),
        (
            "unknown section",
            "---\ntitle: Retry failed uploads\n---\n\n## Context\n\nUploads fail.\n\n\
             ## Acceptance Criteria\n\n- [ ] A failed upload is tried twice.\n\n## Appendix\n\n\
             ### Agent Notes on Acceptance Criteria\n\n- `cargo test upload`\n\n## Notes\n\n\
             - Ask the uploads owner first.\n",
        ),
    ];
    for (case, text) in cases {
        let test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());

        let refusal = edit_with_text(&test_tools, text).unwrap_err();

        assert_eq!(refusal.exit_code(), 3, "{case}");
        assert_eq!(
            find_saved_proposal(&test_tools),
            Some(make_refinement()),
            "{case}"
        );
    }
}

/// `hub groom` matches a new rewrite against the declines by card
/// and both hashes. A decline line that lacks one lets the same
/// rewrite come back the next night.
#[test]
fn decline_proposal_saves_reason_and_removes_file() {
    let test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());

    decline_proposal(&test_tools.tools(), ID, "too broad", make_now()).unwrap();

    let store = ProposalStore::new(test_tools.state_folder());
    let declined = Decline {
        card: Some("DEMO-1".parse().unwrap()),
        title: "Retry failed uploads".to_owned(),
        content_sha256: Some(DRAFT_HASH.to_owned()),
        goals_sha256: "cd34".to_owned(),
        reason: "too broad".to_owned(),
    };
    assert_eq!(store.read_declines().unwrap(), [declined]);
    assert_eq!(find_saved_proposal(&test_tools), None);
}

/// The store makes a file path of the ID a decision gets. An ID such
/// as `../x` must name no file outside the store, or a decline
/// deletes that file.
#[test]
fn decline_proposal_refuses_id_outside_store() {
    let test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());
    let outside = test_tools.state_folder().join("hub/x.json");
    let outside_proposal = Proposal {
        id: "x".to_owned(),
        ..make_refinement()
    };
    fs::write(&outside, serde_json::to_string(&outside_proposal).unwrap()).unwrap();

    let refusal =
        decline_proposal(&test_tools.tools(), "../x", "too broad", make_now()).unwrap_err();

    assert_eq!(refusal.to_string(), "no proposal ../x");
    assert!(outside.exists());
}

/// Regent's `/qg` reads only this JSON. A field renamed or left out
/// here makes `/qg` refuse every proposal, and no other Rust test
/// reads the list.
#[test]
fn print_proposal_list_gives_fields_qg_reads() {
    let test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());

    let outcome = print_proposal_list(&test_tools.tools(), true).unwrap();

    let listed: Value = serde_json::from_str(&outcome.lines.join("\n")).unwrap();
    let expected = json!([{
        "id": ID,
        "kind": "refinement",
        "card": "DEMO-1",
        "title": "Retry failed uploads",
        "context": "An upload that fails is lost.",
        "acceptance_criteria": ["A failed upload is tried again."],
        "checks": ["cargo test"],
        "evidence": ["src/upload.rs:3"],
        "text": format_card_text(&make_refinement()),
        "draft": {
            "context": "Uploads fail.",
            "acceptance_criteria": "- [ ] Uploads work.",
        },
    }]);
    assert_eq!(listed, expected);
}

/// Accept refuses a stale proposal, so `/qg` must not show one as a
/// choice the user can take.
#[test]
fn print_proposal_list_leaves_out_stale_proposals() {
    let test_tools = make_tools_with_proposal(&make_refinement(), make_draft_note());
    let stale = Proposal {
        id: "0c2d".to_owned(),
        state: ProposalState::Stale,
        ..make_refinement()
    };
    ProposalStore::new(test_tools.state_folder())
        .save(&stale)
        .unwrap();

    let outcome = print_proposal_list(&test_tools.tools(), true).unwrap();

    let listed: Value = serde_json::from_str(&outcome.lines.join("\n")).unwrap();
    let ids: Vec<&Value> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["id"])
        .collect();
    assert_eq!(ids, [ID]);
}
