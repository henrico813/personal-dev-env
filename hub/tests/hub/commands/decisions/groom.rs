//! Tests of `hub groom`.

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use hub::decisions::grooming::{GroomOptions, run_groom};
use hub::external::cards::{CardNote, Stage};
use hub::shared::proposals::{FollowUp, Proposal, ProposalKind, ProposalState, ProposalStore};
use hub::shared::{HubError, Outcome};
use serde_json::{Value, json};

use crate::common::{TempFolder, TestTools, make_time, read_script_calls};

/// The model the stand-in routing script prints.
const ROUTED_MODEL: &str = "demo/model#medium";

/// The hash of each draft's text in `add_draft`.
const DRAFT_HASH: &str = "ab12";

/// The row of the project `Demo` with no `goals` line. Its `repo` is
/// this crate's own folder, which exists wherever the tests run.
const ROW_WITHOUT_GOALS: &str = concat!(
    "[project.Demo]\nrepo = '",
    env!("CARGO_MANIFEST_DIR"),
    "'\n"
);

/// Doubles for the project `Demo`, whose row lists the goal note
/// `roadmap.md`, with the draft `DEMO-1` and a routing script that
/// prints `ROUTED_MODEL`. No proposal waits and the groomer has no
/// reply yet.
fn make_groom_tools() -> TestTools {
    let mut test_tools = TestTools::new();
    let roadmap = test_tools.path().join("roadmap.md");
    fs::write(&roadmap, "Uploads never lose a file.\n").unwrap();
    let row = format!("{ROW_WITHOUT_GOALS}goals = ['{}']\n", roadmap.display());
    fs::write(&test_tools.projects_file, row).unwrap();
    add_draft(&mut test_tools, "DEMO-1");
    let routed = json!({"model": ROUTED_MODEL, "effort": "medium", "run_id": "rt-7f3a2c"});
    test_tools.write_script("route", &format!("{routed}\n"), "", 0);
    test_tools
}

/// Puts the draft `key` of the project `Demo` on the board, with
/// `DRAFT_HASH` as the hash of its text.
fn add_draft(test_tools: &mut TestTools, key: &str) {
    let note = CardNote {
        title: "Retry uploads".to_owned(),
        project: "Demo".to_owned(),
        stage: Some(Stage::Draft),
        content_sha256: DRAFT_HASH.to_owned(),
        ..CardNote::default()
    };
    test_tools.cards.stages.insert(key.to_owned(), Stage::Draft);
    test_tools.cards.card_notes.insert(key.to_owned(), note);
}

/// A reply item that changes the draft `DEMO-1` and breaks no proposal
/// rule.
fn make_refinement_item() -> Value {
    json!({
        "kind": "refinement",
        "card": "DEMO-1",
        "content_sha256": DRAFT_HASH,
        "title": "Retry failed uploads",
        "context": "Uploads fail on a slow link.",
        "acceptance_criteria": ["A failed upload retries."],
        "checks": ["cargo test"],
        "evidence": ["src/upload.rs:12"],
    })
}

/// A reply item for a new card titled `title`, which breaks no
/// proposal rule.
fn make_new_card_item(title: &str) -> Value {
    let mut item = make_refinement_item();
    item["kind"] = json!("new_card");
    item["title"] = json!(title);
    item.as_object_mut().unwrap().remove("card");
    item.as_object_mut().unwrap().remove("content_sha256");
    item
}

/// Sets the groomer's next reply to these items, in the JSON asked for.
fn push_reply(test_tools: &TestTools, items: &[Value]) {
    let reply = json!({ "proposals": items }).to_string();
    test_tools.groomer.replies.borrow_mut().push(Ok(reply));
}

/// A waiting proposal for a new card, saved by an earlier run.
fn make_waiting_new_card(id: &str) -> Proposal {
    Proposal {
        id: id.to_owned(),
        kind: ProposalKind::NewCard,
        state: ProposalState::Waiting,
        card: None,
        content_sha256: None,
        title: format!("Add theme {id}"),
        context: "The screen is hard to read at night.".to_owned(),
        acceptance_criteria: vec!["A dark theme can be picked.".to_owned()],
        checks: vec!["cargo test".to_owned()],
        evidence: vec!["src/theme.rs:3".to_owned()],
        goals_sha256: "cd34".to_owned(),
        project: "Demo".to_owned(),
        created_at: "2026-12-24T03:10:00Z".parse().unwrap(),
    }
}

/// A waiting refinement of the draft `card`, made when the hash of its
/// text was `content_sha256`.
fn make_waiting_refinement(id: &str, card: &str, content_sha256: &str) -> Proposal {
    Proposal {
        kind: ProposalKind::Refinement,
        card: Some(card.parse().unwrap()),
        content_sha256: Some(content_sha256.to_owned()),
        ..make_waiting_new_card(id)
    }
}

/// Saves each proposal in the store, as an earlier run left it.
fn save_proposals(test_tools: &TestTools, proposals: &[Proposal]) {
    let store = ProposalStore::new(test_tools.state_folder());
    for proposal in proposals {
        store.save(proposal).unwrap();
    }
}

/// The IDs of the proposals in the store, in order.
fn list_proposal_ids(test_tools: &TestTools) -> Vec<String> {
    let store = ProposalStore::new(test_tools.state_folder());
    let proposals = store.list().unwrap();
    proposals.into_iter().map(|proposal| proposal.id).collect()
}

/// The names of the files and folders in the store's folder and in
/// its `proposals` folder, sorted.
fn list_store_files(test_tools: &TestTools) -> Vec<String> {
    let store_folder = test_tools.state_folder().join("hub");
    let mut names = Vec::new();
    for folder in [store_folder.join("proposals"), store_folder] {
        for entry in fs::read_dir(folder).unwrap() {
            let name = entry.unwrap().file_name();
            names.push(name.to_string_lossy().into_owned());
        }
    }
    names.sort();
    names
}

/// A follow-up note on `file` for `project`, reported by the session
/// of the card `card`, or by a session with no card.
fn make_follow_up(project: &str, card: Option<&str>, file: &str) -> FollowUp {
    let card = card.map(|key| key.parse().unwrap());
    let at = "2026-12-29T22:00:00Z".parse().unwrap();
    FollowUp::new(project, card, file, "Uploads have no retry", at)
}

/// Saves the notes in the store, as `hub report` left them.
fn save_notes(test_tools: &TestTools, notes: &[FollowUp]) {
    let store = ProposalStore::new(test_tools.state_folder());
    store.save_follow_ups(notes).unwrap();
}

/// The file of each note of `project` that no run has consumed, in
/// order.
fn list_unconsumed_files(test_tools: &TestTools, project: &str) -> Vec<String> {
    let store = ProposalStore::new(test_tools.state_folder());
    let unconsumed = store.list_unconsumed_follow_ups(project).unwrap();
    unconsumed.into_iter().map(|note| note.file_ref).collect()
}

/// The file the groomer got on call `index`, counted from 0.
fn read_bundle(test_tools: &TestTools, index: usize) -> String {
    test_tools.groomer.requests.borrow()[index].bundle.clone()
}

/// Runs `hub groom --project Demo` at `2026-12-30T03:10`, with
/// `--dry-run` when `dry_run`.
fn groom_demo(test_tools: &TestTools, dry_run: bool) -> Result<Outcome, HubError> {
    groom_demo_with_max(test_tools, 3, dry_run)
}

/// Runs `groom_demo` with `--max` set to `max`.
fn groom_demo_with_max(
    test_tools: &TestTools,
    max: usize,
    dry_run: bool,
) -> Result<Outcome, HubError> {
    let options = GroomOptions {
        project: Some("Demo"),
        max,
        dry_run,
    };
    let now = make_time("2026-12-30T03:10:00+00:00[+00:00]");
    run_groom(&test_tools.tools(), &options, &now)
}

/// Adds `row` to the end of the projects file.
fn append_project_row(test_tools: &TestTools, row: &str) {
    let mut text = fs::read_to_string(&test_tools.projects_file).unwrap();
    text.push_str(row);
    fs::write(&test_tools.projects_file, text).unwrap();
}

/// Adds the project `name`, whose row lists the goal note `<name>.md`
/// and whose `repo` is this crate's folder. It has no card.
fn add_project_with_goals(test_tools: &TestTools, name: &str) {
    let goal_note = test_tools.path().join(format!("{name}.md"));
    fs::write(&goal_note, "Every upload finishes.\n").unwrap();
    let row = format!(
        "[project.{name}]\nrepo = '{}'\ngoals = ['{}']\n",
        env!("CARGO_MANIFEST_DIR"),
        goal_note.display()
    );
    append_project_row(test_tools, &row);
}

/// Runs `hub groom` with no `--project` at `2026-12-30T03:10`.
fn groom_without_project(test_tools: &TestTools) -> Result<Outcome, HubError> {
    let options = GroomOptions {
        project: None,
        max: 3,
        dry_run: false,
    };
    let now = make_time("2026-12-30T03:10:00+00:00[+00:00]");
    run_groom(&test_tools.tools(), &options, &now)
}

/// The ID of the saved proposal titled `title`.
fn find_saved_id(test_tools: &TestTools, title: &str) -> String {
    let store = ProposalStore::new(test_tools.state_folder());
    let proposals = store.list().unwrap();
    let saved = proposals
        .into_iter()
        .find(|proposal| proposal.title == title);
    let Some(saved) = saved else {
        panic!("no proposal titled {title}");
    };
    saved.id
}

/// Nothing checks the proposal rules again when the user accepts a
/// proposal. An item that breaks one, or that is not the shape asked
/// for, must not reach the store, and must not stop the items after it
/// from being saved.
#[test]
fn run_groom_saves_only_items_that_pass() {
    let test_tools = make_groom_tools();
    // The bundle writes `new` where a new card's key would go.
    let mut new_card_named_new = make_new_card_item("Add a dark theme");
    new_card_named_new["card"] = json!("new");
    let mut unknown_kind = make_new_card_item("Show upload speed");
    unknown_kind["kind"] = json!("new-card");
    let items = [new_card_named_new, unknown_kind, make_refinement_item()];
    push_reply(&test_tools, &items);

    let outcome = groom_demo(&test_tools, false).unwrap();

    let store = ProposalStore::new(test_tools.state_folder());
    let saved = store.list().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].card, Some("DEMO-1".parse().unwrap()));
    assert_eq!(
        outcome.lines,
        [
            "refused item 1: proposal.fields".to_owned(),
            "refused item 2: proposal.fields".to_owned(),
            format!(
                "saved {} refinement DEMO-1: Retry failed uploads",
                saved[0].id
            ),
        ]
    );
}

/// Accepting two proposals for one card would make the same card twice,
/// or change one draft twice. A new card titled as a waiting one, in
/// other case, and a second refinement of one draft in the same reply
/// must be refused.
#[test]
fn run_groom_refuses_repeated_proposals() {
    let test_tools = make_groom_tools();
    save_proposals(&test_tools, &[make_waiting_new_card("0a")]);
    let items = [
        make_new_card_item("add theme 0A"),
        make_refinement_item(),
        make_refinement_item(),
    ];
    push_reply(&test_tools, &items);

    let outcome = groom_demo(&test_tools, false).unwrap();

    let refused: Vec<&str> = outcome
        .lines
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("refused"))
        .collect();
    assert_eq!(
        refused,
        [
            "refused item 1: proposal.title",
            "refused item 3: proposal.target"
        ]
    );
    assert_eq!(list_proposal_ids(&test_tools).len(), 2);
}

/// The user reads every waiting proposal, so a run must not push the
/// pile past 5. With 3 waiting, a reply of 3 good items saves 2.
#[test]
fn run_groom_saves_no_more_than_allowance() {
    let test_tools = make_groom_tools();
    let waiting = ["0a", "0b", "0c"].map(make_waiting_new_card);
    save_proposals(&test_tools, &waiting);
    let items = ["Add a dark theme", "Show upload speed", "Resume uploads"];
    push_reply(&test_tools, &items.map(make_new_card_item));

    groom_demo(&test_tools, false).unwrap();

    assert_eq!(list_proposal_ids(&test_tools).len(), 5);
}

/// One run adds at most 3 proposals to what the user must read, and
/// `--max` lowers that. Without the cap, a reply of 4 good items
/// would save all 4.
#[test]
fn run_groom_caps_saves_per_run() {
    let cases = [("max-above-three", 5, 3), ("max-one", 1, 1)];
    let titles = [
        "Add a dark theme",
        "Show upload speed",
        "Resume uploads",
        "Sort uploads",
    ];

    for (case_name, max, expected_saved) in cases {
        let test_tools = make_groom_tools();
        push_reply(&test_tools, &titles.map(make_new_card_item));

        groom_demo_with_max(&test_tools, max, false).unwrap();

        let saved = list_proposal_ids(&test_tools).len();
        assert_eq!(saved, expected_saved, "{case_name}");
    }
}

/// A model session costs money and minutes. With 5 proposals waiting
/// its reply could not be saved, so the run must end before it asks
/// the routing script or the groomer.
#[test]
fn run_groom_refuses_five_waiting_before_model() {
    let test_tools = make_groom_tools();
    let waiting = ["0a", "0b", "0c", "0d", "0e"].map(make_waiting_new_card);
    save_proposals(&test_tools, &waiting);

    let refusal = groom_demo(&test_tools, false).unwrap_err();

    assert!(
        matches!(&refusal, HubError::NotDone(text) if text == "5 proposals wait"),
        "{refusal:?}"
    );
    assert!(test_tools.groomer.requests.borrow().is_empty());
    assert!(read_script_calls(&test_tools.route_script.script).is_empty());
}

/// A dry run is how the user tries the groomer on a real project. It
/// must leave the store as it was, with no new proposal, the stale
/// one still there and no lock file.
#[test]
fn run_groom_dry_run_leaves_store_unchanged() {
    let test_tools = make_groom_tools();
    let stale = Proposal {
        state: ProposalState::Stale,
        ..make_waiting_new_card("0a")
    };
    save_proposals(&test_tools, &[stale]);
    push_reply(&test_tools, &[make_refinement_item()]);

    groom_demo(&test_tools, true).unwrap();

    assert_eq!(list_store_files(&test_tools), ["0a.json", "proposals"]);
}

/// The user reads nothing else from a dry run, so it must print each
/// proposal's whole text under its summary. A line at column 0 would
/// read as the start of the next proposal.
#[test]
fn run_groom_dry_run_prints_proposal_text() {
    let test_tools = make_groom_tools();
    let mut item = make_refinement_item();
    item["context"] = json!("Uploads fail on a slow link.\nThe user loses the file.");
    push_reply(&test_tools, &[item]);

    let outcome = groom_demo(&test_tools, true).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "would save refinement DEMO-1: Retry failed uploads",
            "  Context: Uploads fail on a slow link.",
            "  The user loses the file.",
            "  - [ ] A failed upload retries.",
            "  check: cargo test",
            "  evidence: src/upload.rs:12",
        ]
    );
}

/// The groomer ranks drafts by the project's goals. A project with
/// no row or no `goals` must be refused before any model runs, with
/// a line that says which of the two is missing.
#[test]
fn run_groom_needs_project_row_with_goals() {
    let cases = [
        ("no-row", "", "project not mapped: add [project.Demo] to "),
        ("no-goals", ROW_WITHOUT_GOALS, "Demo lists no goals"),
    ];
    let test_tools = make_groom_tools();

    for (case_name, projects, expected_start) in cases {
        fs::write(&test_tools.projects_file, projects).unwrap();

        let refusal = groom_demo(&test_tools, false).unwrap_err();

        let HubError::NotDone(text) = &refusal else {
            panic!("{case_name}: {refusal:?}");
        };
        assert!(text.starts_with(expected_start), "{case_name}: {text}");
    }
    assert!(test_tools.groomer.requests.borrow().is_empty());
}

/// A refinement changes the draft as it was when the groomer read it.
/// Once the user edits that draft or moves it out of the draft stage
/// the proposal must go, or accepting it would undo the edit or
/// change a card a worker builds. A proposal already marked stale
/// goes too. A card that cannot be read keeps its proposal, so a
/// vault that is down does not empty the store.
#[test]
fn run_groom_removes_stale_proposals() {
    let mut test_tools = make_groom_tools();
    add_draft(&mut test_tools, "DEMO-2");
    add_draft(&mut test_tools, "DEMO-3");
    // DEMO-3 moved to todo with its text, and so its hash, unchanged.
    let moved_note = test_tools.cards.card_notes.get_mut("DEMO-3").unwrap();
    moved_note.stage = Some(Stage::Todo);
    let proposals = [
        make_waiting_refinement("0a", "DEMO-1", "an-older-hash"),
        make_waiting_refinement("0b", "DEMO-2", DRAFT_HASH),
        make_waiting_refinement("0c", "DEMO-9", DRAFT_HASH),
        make_waiting_refinement("0d", "DEMO-3", DRAFT_HASH),
        Proposal {
            state: ProposalState::Stale,
            ..make_waiting_refinement("0e", "DEMO-2", DRAFT_HASH)
        },
    ];
    save_proposals(&test_tools, &proposals);
    push_reply(&test_tools, &[]);

    groom_demo(&test_tools, false).unwrap();

    assert_eq!(list_proposal_ids(&test_tools), ["0b", "0c"]);
}

/// A model writes words around its answer, and may quote the empty
/// shape first. A run that needs the whole reply to be JSON, or that
/// takes the first object, would save nothing on every real run.
#[test]
fn run_groom_reads_reply_json_after_prose() {
    let test_tools = make_groom_tools();
    let answer = json!({ "proposals": [make_refinement_item()] });
    let reply =
        format!("With no idea I would reply {{\"proposals\": []}}.\n```json\n{answer}\n```\nDone.");
    test_tools.groomer.replies.borrow_mut().push(Ok(reply));

    groom_demo(&test_tools, false).unwrap();

    assert_eq!(list_proposal_ids(&test_tools).len(), 1);
}

/// A model sometimes answers in prose. The run asks once more and
/// then gives up, so a broken model cannot loop, and it saves nothing.
#[test]
fn run_groom_fails_after_two_bad_replies() {
    let test_tools = make_groom_tools();
    let bad_replies = ["I found nothing to suggest.", r#"{"cards": []}"#];
    for reply in bad_replies {
        let reply = Ok(reply.to_owned());
        test_tools.groomer.replies.borrow_mut().push(reply);
    }

    let failure = groom_demo(&test_tools, false).unwrap_err();

    assert!(matches!(failure, HubError::NotDone(_)), "{failure:?}");
    assert_eq!(test_tools.groomer.requests.borrow().len(), 2);
    assert!(list_proposal_ids(&test_tools).is_empty());
}

/// The routing table gives the groomer its own model under the job
/// kind `card-groom`. Asking for another kind would run it on a model
/// the user did not pick for it.
#[test]
fn run_groom_routes_as_card_groom() {
    let test_tools = make_groom_tools();
    push_reply(&test_tools, &[]);

    groom_demo(&test_tools, false).unwrap();

    assert_eq!(
        read_script_calls(&test_tools.route_script.script),
        [["card-groom", "--start", "opencode-cli"]]
    );
    assert_eq!(test_tools.groomer.requests.borrow()[0].model, ROUTED_MODEL);
}

/// The groomer may refine only the project's own drafts, and a
/// refinement passes only with the hash the bundle gives. Another
/// project's drafts in the bundle, or a lost hash, would give
/// proposals that are saved for the wrong project or always refused.
#[test]
fn run_groom_bundles_project_drafts_with_hashes() {
    let mut test_tools = make_groom_tools();
    add_draft(&mut test_tools, "OTHER-1");
    let other_note = test_tools.cards.card_notes.get_mut("OTHER-1").unwrap();
    other_note.project = "Other".to_owned();
    push_reply(&test_tools, &[make_refinement_item()]);

    groom_demo(&test_tools, false).unwrap();

    let requests = test_tools.groomer.requests.borrow();
    let bundle = &requests[0].bundle;
    assert!(bundle.contains("## DEMO-1:"), "{bundle}");
    assert!(
        bundle.contains(&format!("content_sha256: {DRAFT_HASH}")),
        "{bundle}"
    );
    assert!(bundle.contains("Uploads never lose a file."), "{bundle}");
    assert!(!bundle.contains("OTHER-1"), "{bundle}");
}

/// A decline matches an item only under the goals it was made with.
/// A saved hash that changes while the goals stay the same, or stays
/// the same when they change, makes a decline never match or never
/// expire.
#[test]
fn run_groom_saves_hash_that_tracks_goals() {
    let test_tools = make_groom_tools();
    let options = GroomOptions {
        project: Some("Demo"),
        max: 3,
        dry_run: false,
    };
    let roadmap = test_tools.path().join("roadmap.md");
    // Each run saves one new card, on its own clock.
    let groom_at = |time: &str, title: &str| {
        push_reply(&test_tools, &[make_new_card_item(title)]);
        run_groom(&test_tools.tools(), &options, &make_time(time)).unwrap();
    };

    groom_at("2026-12-30T03:10:00+00:00[+00:00]", "Add a dark theme");
    groom_at("2026-12-30T04:10:00+00:00[+00:00]", "Show upload speed");
    // The user rewrites the goals before the third run.
    fs::write(&roadmap, "Uploads resume after a lost link.\n").unwrap();
    groom_at("2026-12-30T05:10:00+00:00[+00:00]", "Resume uploads");

    let store = ProposalStore::new(test_tools.state_folder());
    let mut saved = store.list().unwrap();
    saved.sort_by_key(|proposal| proposal.created_at);
    let hashes: Vec<&str> = saved
        .iter()
        .map(|proposal| proposal.goals_sha256.as_str())
        .collect();
    assert_eq!(hashes.len(), 3);
    assert_eq!(hashes[0], hashes[1]);
    assert_ne!(hashes[2], hashes[0]);
}

/// The store names each proposal's file by its ID. A run that reused
/// an earlier run's ID would replace a proposal the user has not read.
#[test]
fn run_groom_keeps_proposals_of_earlier_runs() {
    let test_tools = make_groom_tools();
    let options = GroomOptions {
        project: Some("Demo"),
        max: 3,
        dry_run: false,
    };
    // Two runs in one process differ only by their clock.
    let runs = [
        ("2026-12-30T03:10:00+00:00[+00:00]", "Add a dark theme"),
        ("2026-12-30T04:10:00+00:00[+00:00]", "Show upload speed"),
    ];

    for (time, title) in runs {
        push_reply(&test_tools, &[make_new_card_item(title)]);
        run_groom(&test_tools.tools(), &options, &make_time(time)).unwrap();
    }

    let store = ProposalStore::new(test_tools.state_folder());
    let mut titles: Vec<String> = store
        .list()
        .unwrap()
        .into_iter()
        .map(|proposal| proposal.title)
        .collect();
    titles.sort();
    assert_eq!(titles, ["Add a dark theme", "Show upload speed"]);
}

/// A run with no project grooms first the project with the fewest
/// proposals for the user to read, so it gets the allowance when
/// little is left. Each project's lines come under a line with its
/// name, such as `Other:`.
#[test]
fn run_groom_prints_projects_fewest_waiting_first() {
    let test_tools = make_groom_tools();
    add_project_with_goals(&test_tools, "Other");
    save_proposals(&test_tools, &[make_waiting_new_card("0a")]);
    push_reply(&test_tools, &[make_new_card_item("Add a dark theme")]);
    push_reply(&test_tools, &[make_refinement_item()]);

    let outcome = groom_without_project(&test_tools).unwrap();

    let other_id = find_saved_id(&test_tools, "Add a dark theme");
    let demo_id = find_saved_id(&test_tools, "Retry failed uploads");
    assert_eq!(
        outcome.lines,
        [
            "Other:".to_owned(),
            format!("  saved {other_id} new_card new: Add a dark theme"),
            "Demo:".to_owned(),
            format!("  saved {demo_id} refinement DEMO-1: Retry failed uploads"),
        ]
    );
}

/// The user reads every proposal, so a run with no project saves at
/// most 3 in all. What one project leaves goes to the next, and a
/// project after the allowance is used up gets no model session.
#[test]
fn run_groom_shares_allowance_across_projects() {
    let test_tools = make_groom_tools();
    add_project_with_goals(&test_tools, "Other");
    add_project_with_goals(&test_tools, "Zed");
    let demo_items = [
        make_refinement_item(),
        make_new_card_item("Add a dark theme"),
    ];
    push_reply(&test_tools, &demo_items);
    let other_items = ["Show upload speed", "Resume uploads"].map(make_new_card_item);
    push_reply(&test_tools, &other_items);

    let outcome = groom_without_project(&test_tools).unwrap();

    assert_eq!(list_proposal_ids(&test_tools).len(), 3);
    assert_eq!(
        outcome.lines.last().unwrap(),
        "skipped Zed: no proposals left this run"
    );
    assert_eq!(test_tools.groomer.requests.borrow().len(), 2);
}

/// One project whose groomer fails must not stop the grooming of the
/// others. The run still ends in an error that names that project, so
/// the job's run shows what failed.
#[test]
fn run_groom_goes_on_after_project_fails() {
    let test_tools = make_groom_tools();
    add_project_with_goals(&test_tools, "Other");
    let failed_reply = Err("model down".to_owned());
    test_tools.groomer.replies.borrow_mut().push(failed_reply);
    push_reply(&test_tools, &[make_new_card_item("Add a dark theme")]);

    let failure = groom_without_project(&test_tools).unwrap_err();

    let HubError::PartlyDone { done, error } = &failure else {
        panic!("{failure:?}");
    };
    assert!(done.starts_with("Other:\n  saved "), "{done}");
    assert_eq!(error.to_string(), "Demo: model down");
    assert_eq!(list_proposal_ids(&test_tools).len(), 1);
}

/// Until the user adds a `goals` line, the idle job finds no project
/// to groom. It must end with one plain line, no error and no model
/// session, so the job does not report a failure to the phone.
#[test]
fn run_groom_prints_line_when_no_goals() {
    let test_tools = make_groom_tools();
    fs::write(&test_tools.projects_file, ROW_WITHOUT_GOALS).unwrap();

    let outcome = groom_without_project(&test_tools).unwrap();

    assert_eq!(outcome.lines, ["no project lists goals"]);
    assert!(test_tools.groomer.requests.borrow().is_empty());
}

/// The groomer may turn a note into a new card. A note it got twice
/// would be suggested twice, and a note of another project would be
/// suggested for the wrong board.
#[test]
fn run_groom_gives_groomer_project_notes_once() {
    let test_tools = make_groom_tools();
    let notes = [
        make_follow_up("Demo", Some("DEMO-7"), "src/upload.rs"),
        make_follow_up("Demo", None, "src/cli.rs"),
        make_follow_up("Other", Some("OTH-2"), "src/theme.rs"),
    ];
    save_notes(&test_tools, &notes);
    push_reply(&test_tools, &[]);
    push_reply(&test_tools, &[]);

    groom_demo(&test_tools, false).unwrap();
    groom_demo(&test_tools, false).unwrap();

    let first_bundle = read_bundle(&test_tools, 0);
    let card_line = "- DEMO-7, src/upload.rs: Uploads have no retry\n";
    let no_card_line = "- no card, src/cli.rs: Uploads have no retry\n";
    assert!(first_bundle.contains(card_line), "{first_bundle}");
    assert!(first_bundle.contains(no_card_line), "{first_bundle}");
    assert!(!first_bundle.contains("src/theme.rs"), "{first_bundle}");
    let second_bundle = read_bundle(&test_tools, 1);
    let ends_with_no_notes = second_bundle.ends_with("# Follow-up notes\n\nNone.\n");
    assert!(ends_with_no_notes, "{second_bundle}");
    assert_eq!(
        list_unconsumed_files(&test_tools, "Other"),
        ["src/theme.rs"]
    );
}

/// A dry run is a trial that saves no proposal. If it marked the
/// notes consumed, the real run after it would never show them to the
/// groomer.
#[test]
fn run_groom_dry_run_marks_no_note() {
    let test_tools = make_groom_tools();
    let note = make_follow_up("Demo", Some("DEMO-7"), "src/upload.rs");
    save_notes(&test_tools, &[note]);
    push_reply(&test_tools, &[]);

    groom_demo(&test_tools, true).unwrap();

    assert_eq!(
        list_unconsumed_files(&test_tools, "Demo"),
        ["src/upload.rs"]
    );
}

/// A proposal save that fails after the groomer replied saved nothing
/// the notes led to, so the run must leave them unconsumed.
#[test]
fn run_groom_failed_save_marks_no_note() {
    let mut test_tools = make_groom_tools();
    let note = make_follow_up("Demo", Some("DEMO-7"), "src/upload.rs");
    save_notes(&test_tools, &[note]);
    // The lock made the folder before the groomer starts, so a plain
    // file put in its place now makes the save fail.
    let proposals = test_tools.state_folder().join("hub/proposals");
    test_tools.groomer.on_suggest = Some(Box::new(move || {
        let _ = fs::remove_dir_all(&proposals);
        fs::write(&proposals, "").unwrap();
    }));
    push_reply(&test_tools, &[make_refinement_item()]);

    let failure = groom_demo(&test_tools, false).unwrap_err();

    let proposals = test_tools.state_folder().join("hub/proposals");
    assert!(
        matches!(&failure, HubError::File { path, .. } if *path == proposals),
        "{failure:?}"
    );
    assert_eq!(
        list_unconsumed_files(&test_tools, "Demo"),
        ["src/upload.rs"]
    );
}

/// A groomer session takes minutes, and a worker can report in that
/// time. The groomer never saw that note, so the run must leave it
/// for the next one.
#[test]
fn run_groom_leaves_note_saved_during_session() {
    let mut test_tools = make_groom_tools();
    let early_note = make_follow_up("Demo", Some("DEMO-7"), "src/upload.rs");
    save_notes(&test_tools, &[early_note]);
    let late_notes = [make_follow_up("Demo", None, "src/cli.rs")];
    let store = ProposalStore::new(test_tools.state_folder());
    let save_late_notes = move || store.save_follow_ups(&late_notes).unwrap();
    test_tools.groomer.on_suggest = Some(Box::new(save_late_notes));
    push_reply(&test_tools, &[]);

    groom_demo(&test_tools, false).unwrap();

    assert_eq!(list_unconsumed_files(&test_tools, "Demo"), ["src/cli.rs"]);
}

/// Tells whether another thread can take the proposal lock within 5
/// seconds, as any other command that takes it would.
fn can_take_proposal_lock(state_folder: &Path) -> bool {
    let state_folder = state_folder.to_owned();
    let (sender, receiver) = mpsc::channel();
    // A lock that another run holds blocks this thread, so the wait
    // has a limit and the test fails instead of hanging.
    thread::spawn(move || {
        let locked = ProposalStore::new(&state_folder).lock();
        let _ = sender.send(locked.is_ok());
    });
    receiver.recv_timeout(Duration::from_secs(5)) == Ok(true)
}

/// The idle groom job can run its groomer for many minutes while the
/// user reviews proposals. A run that held the proposal lock that long
/// would keep every other command that takes it out until it ended.
#[test]
fn run_groom_frees_proposal_lock_during_groomer() {
    let mut test_tools = make_groom_tools();
    let state_folder = test_tools.state_folder().to_owned();
    let was_free = Rc::new(Cell::new(false));
    let seen_free = Rc::clone(&was_free);
    test_tools.groomer.on_suggest = Some(Box::new(move || {
        seen_free.set(can_take_proposal_lock(&state_folder));
    }));
    push_reply(&test_tools, &[make_refinement_item()]);

    groom_demo(&test_tools, false).unwrap();

    assert!(was_free.get());
    assert_eq!(list_proposal_ids(&test_tools).len(), 1);
}

/// A project left long without a run can pile up notes, and one note
/// can be very long. With no cap the groomer would get a file too big
/// to read. The notes past the cap must wait, not be lost.
#[test]
fn run_groom_caps_note_count_and_length() {
    let test_tools = make_groom_tools();
    let at = "2026-12-29T22:00:00Z".parse().unwrap();
    let mut notes = vec![FollowUp::new(
        "Demo",
        None,
        "src/long.rs",
        &"x".repeat(5000),
        at,
    )];
    for number in 1..=20 {
        notes.push(make_follow_up("Demo", None, &format!("src/f{number}.rs")));
    }
    save_notes(&test_tools, &notes);
    push_reply(&test_tools, &[]);

    groom_demo(&test_tools, false).unwrap();

    let bundle = read_bundle(&test_tools, 0);
    let note_lines: Vec<&str> = bundle
        .lines()
        .filter(|line| line.starts_with("- no card"))
        .collect();
    assert_eq!(note_lines.len(), 20, "{bundle}");
    assert_eq!(note_lines[0].chars().count(), 1000);
    assert!(note_lines[0].ends_with("..."));
    assert_eq!(list_unconsumed_files(&test_tools, "Demo"), ["src/f20.rs"]);
}

/// A groom typed while the idle job runs waits for it, which can take
/// many minutes. With no line the user cannot tell a wait from a hang.
#[test]
fn hub_groom_announces_wait_for_other_run() {
    let folder = TempFolder::new();
    let home = folder.path();
    // The row must list goals, or the run stops before it locks.
    fs::create_dir_all(home.join(".config/pde")).unwrap();
    let roadmap = home.join("roadmap.md");
    fs::write(&roadmap, "Uploads never lose a file.\n").unwrap();
    let row = format!("{ROW_WITHOUT_GOALS}goals = ['{}']\n", roadmap.display());
    fs::write(home.join(".config/pde/hub-projects.toml"), row).unwrap();
    let store_folder = home.join(".local/state/pde/hub");
    fs::create_dir_all(&store_folder).unwrap();
    // This test holds the run lock, as the idle job's run would.
    let other_run = File::create(store_folder.join("groom.lock")).unwrap();
    other_run.lock().unwrap();

    // The child gets only these variables, so the user's own store and
    // groomer are never reached.
    let mut child = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["groom", "--project", "Demo"])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", home.display()))
        .env("HOME", home)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    // The first line is read on its own thread, so a run that prints
    // nothing fails this test instead of hanging it.
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stderr).read_line(&mut line);
        let _ = sender.send(line);
    });
    let first_line = receiver.recv_timeout(Duration::from_secs(10));
    // The run would wait for the lock forever, so it is stopped here.
    child.kill().unwrap();
    child.wait().unwrap();

    assert_eq!(
        first_line.as_deref(),
        Ok("hub: another hub groom run is going; waiting for it\n")
    );
}

/// A waiting proposal's file can change while the groomer works, such
/// as a new title. A run that checked only the titles it read at the
/// start would save a second proposal with the new title.
#[test]
fn run_groom_refuses_title_edited_during_groomer() {
    let mut test_tools = make_groom_tools();
    save_proposals(&test_tools, &[make_waiting_new_card("0c")]);
    let store = ProposalStore::new(test_tools.state_folder());
    let edit_title = move || {
        let mut edited = store.list().unwrap().remove(0);
        edited.title = "Edited title".to_owned();
        store.save(&edited).unwrap();
    };
    test_tools.groomer.on_suggest = Some(Box::new(edit_title));
    push_reply(&test_tools, &[make_new_card_item("edited TITLE")]);

    let outcome = groom_demo(&test_tools, false).unwrap();

    assert_eq!(outcome.lines, ["refused item 1: proposal.title"]);
    assert_eq!(list_proposal_ids(&test_tools), ["0c"]);
}
