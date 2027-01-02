//! Tests of `hub artifacts`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime};

use hub::decisions::reading_list::{
    AddArtifactRequest, ArtifactDecisionKind, ArtifactSource, MAX_ARTIFACT_BYTES, run_add_artifact,
    run_decide_artifact, run_list_artifacts, run_remove_artifact, run_show_artifact,
};
use hub::external::cards::{CardNote, Stage};
use hub::external::herdr::AgentStatus;
use hub::shared::HubError;
use serde_json::{Value, json};

use crate::common::{TempFolder, TestTools, make_agent, make_time};

/// Fixed timestamp used by artifact tests.
const TEST_NOW: &str = "2027-01-01T10:00:00+00:00[UTC]";

/// Test tools whose current pane runs the agent `name`.
fn make_tools_as_agent(name: &str) -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent(name, AgentStatus::Working));
    test_tools.own_pane = Some(format!("w1:{name}"));
    test_tools
}

/// Writes `text` to `name` inside the test folder and returns its path.
fn write_sample_file(test_tools: &TestTools, name: &str, text: &str) -> PathBuf {
    let path = test_tools.path().join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, text).unwrap();
    path
}

/// Builds a file-backed `AddArtifactRequest` with optional `kind`.
fn make_file_request(path: PathBuf, kind: Option<&str>) -> AddArtifactRequest {
    AddArtifactRequest {
        source: ArtifactSource::File(path),
        title: None,
        kind: kind.map(str::to_owned),
        card: None,
    }
}

/// Writes a `BoardReading` `board-snapshot.json` with `all_keys` and
/// `open_keys` so `board::snapshot::load_snapshot` parses it.
fn write_board_snapshot(test_tools: &TestTools, all_keys: &[&str], open_keys: &[&str]) {
    let hub_dir = test_tools.state_folder().join("hub");
    fs::create_dir_all(&hub_dir).unwrap();
    let cards: Vec<Value> = open_keys
        .iter()
        .map(|key| {
            json!({
                "key": key,
                "stage": "Active",
                "project": "Demo",
                "title": "Sample card",
                "workers": []
            })
        })
        .collect();
    let body = json!({
        "read_at": "10:00",
        "read_on": "2027-01-01",
        "took": { "secs": 0, "nanos": 100 },
        "cards": cards,
        "card_keys": all_keys,
        "questions": [],
        "waiting": [],
        "sessions": [],
        "gauges": { "watch": null, "disk": null },
        "events": [],
        "no_hub": false,
        "runs": [],
        "problems": [],
        "pull_requests": null,
        "board": null
    });
    fs::write(hub_dir.join("board-snapshot.json"), body.to_string()).unwrap();
}

/// Runs `hub artifacts --json` and returns the parsed JSON object.
fn list_artifacts_payload(test_tools: &TestTools, include_all: bool) -> Value {
    let outcome = run_list_artifacts(&test_tools.tools(), include_all, true).unwrap();
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// Runs `hub artifacts --json` and returns the parsed `artifacts` array.
fn list_artifacts_json(test_tools: &TestTools, include_all: bool) -> Vec<Value> {
    list_artifacts_payload(test_tools, include_all)["artifacts"]
        .as_array()
        .unwrap()
        .clone()
}

/// Runs the built `hub artifacts` binary against `home`, optionally
/// piping `stdin_text`, and returns its standard output.
fn run_hub_artifacts_bin(home: &Path, args: &[&str], stdin_text: Option<&str>) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hub"));
    command
        .env_clear()
        .env("HOME", home)
        .env("HERDR_SOCKET_PATH", home.join("herdr.sock"))
        .arg("artifacts")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_text.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().unwrap();
    if let Some(text) = stdin_text {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(text.as_bytes()).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success(),
        "hub artifacts {args:?} failed: {stderr}"
    );
    stdout
}

/// Agents must be able to add any plain text file, such as a plan, and
/// regent must read its ID, kind, card, owner, `own_session` and
/// resolved path from JSON.
#[test]
fn run_add_artifact_stores_file_metadata() {
    let test_tools = make_tools_as_agent("demo-12-plan");
    let now = make_time(TEST_NOW);
    let plan = write_sample_file(&test_tools, "DEMO-12 Retry plan.md", "# Plan\n\nStep 1.\n");
    let resolved = fs::canonicalize(&plan).unwrap();

    let added = run_add_artifact(
        &test_tools.tools(),
        &make_file_request(plan, Some("plan")),
        &now,
    )
    .unwrap();
    let payload = list_artifacts_payload(&test_tools, false);
    let items = payload["artifacts"].as_array().unwrap();

    assert_eq!(added.lines, ["added a1: DEMO-12 Retry plan"]);
    assert_eq!(payload["own_session"], "demo-12-plan");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], "a1");
    assert_eq!(items[0]["kind"], "plan");
    assert_eq!(items[0]["card"], "DEMO-12");
    assert_eq!(items[0]["path"], resolved.display().to_string());
    assert_eq!(items[0]["session"], "demo-12-plan");
    assert_eq!(items[0]["owner"], "worker");
    assert_eq!(items[0]["waiting"], true);
}

/// Re-adding a previously approved file must update the existing entry
/// in place and make it wait on review again instead of adding a second
/// row.
#[test]
fn run_add_artifact_reopens_approved_file() {
    let test_tools = make_tools_as_agent("demo-12-plan");
    let now = make_time(TEST_NOW);
    let plan = write_sample_file(&test_tools, "DEMO-12 Retry plan.md", "# Plan\n");
    let request = make_file_request(plan, Some("plan"));

    run_add_artifact(&test_tools.tools(), &request, &now).unwrap();
    run_decide_artifact(
        &test_tools.tools(),
        "a1",
        ArtifactDecisionKind::Approved,
        None,
        &now,
    )
    .unwrap();
    let updated = run_add_artifact(&test_tools.tools(), &request, &now).unwrap();
    let items = list_artifacts_json(&test_tools, false);

    assert_eq!(updated.lines, ["updated a1: DEMO-12 Retry plan"]);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], "a1");
    assert_eq!(items[0]["waiting"], true);
}

/// Code diffs, cards and PR text often come from piped commands rather
/// than saved files. Updating a hub stdin artifact by title must keep
/// hub ownership and replace the stored body in place.
#[test]
fn run_add_artifact_updates_hub_stdin_body() {
    let test_tools = make_tools_as_agent("kanban-hub-9");
    let now = make_time(TEST_NOW);
    let first = AddArtifactRequest {
        source: ArtifactSource::Text("--- a/app.ts\n+++ b/app.ts\n-old\n+new\n".to_owned()),
        title: Some("Login timeout diff".to_owned()),
        kind: Some("diff".to_owned()),
        card: Some("DEMO-12".parse().unwrap()),
    };
    let second = AddArtifactRequest {
        source: ArtifactSource::Text("--- a/app.ts\n+++ b/app.ts\n-old\n+newer\n".to_owned()),
        title: Some("Login timeout diff".to_owned()),
        kind: Some("diff".to_owned()),
        card: None,
    };

    run_add_artifact(&test_tools.tools(), &first, &now).unwrap();
    let updated = run_add_artifact(&test_tools.tools(), &second, &now).unwrap();
    let shown = run_show_artifact(&test_tools.tools(), "a1").unwrap();
    let items = list_artifacts_json(&test_tools, false);

    assert_eq!(updated.lines, ["updated a1: Login timeout diff"]);
    assert_eq!(items[0]["owner"], "hub");
    assert_eq!(items[0]["card"], "DEMO-12");
    assert_eq!(items[0]["stored"], true);
    assert_eq!(
        shown.lines,
        ["--- a/app.ts", "+++ b/app.ts", "-old", "+newer"]
    );
}

/// The real CLI binary must accept piped stdin text and also let
/// `hub artifacts show` print both stored stdin bodies and file
/// artifacts.
#[test]
fn hub_artifacts_pipes_stdin_and_shows() {
    let folder = TempFolder::new();
    let home = folder.path();
    let plan = home.join("plan.md");
    fs::write(&plan, "# Plan\n\nStep 1.\n").unwrap();

    // Pipe a diff through standard input and add a regular file.
    let piped = run_hub_artifacts_bin(
        home,
        &["add", "-", "--title", "Pipe diff", "--kind", "diff"],
        Some("-old\n+new\n"),
    );
    let added_file = run_hub_artifacts_bin(home, &["add", plan.to_str().unwrap()], None);

    // Show both the stored stdin body and the path-backed file.
    let shown_pipe = run_hub_artifacts_bin(home, &["show", "a1"], None);
    let shown_file = run_hub_artifacts_bin(home, &["show", "a2"], None);

    assert_eq!(piped.trim(), "added a1: Pipe diff");
    assert_eq!(added_file.trim(), "added a2: plan");
    assert_eq!(shown_pipe, "-old\n+new\n");
    assert_eq!(shown_file, "# Plan\n\nStep 1.\n");
}

/// Removing a stdin artifact must also remove its body file under the
/// hub folder so stale text does not pile up on disk.
#[test]
fn run_remove_artifact_deletes_stored_body() {
    let test_tools = make_tools_as_agent("kanban-hub-9");
    let now = make_time(TEST_NOW);
    let request = AddArtifactRequest {
        source: ArtifactSource::Text("PR body text\n".to_owned()),
        title: Some("PR #12 text".to_owned()),
        kind: Some("pr".to_owned()),
        card: None,
    };
    run_add_artifact(&test_tools.tools(), &request, &now).unwrap();
    let first_path = list_artifacts_json(&test_tools, false)[0]["path"]
        .as_str()
        .unwrap()
        .to_owned();
    let body_path = PathBuf::from(first_path);

    let removed = run_remove_artifact(&test_tools.tools(), "a1").unwrap();

    assert_eq!(removed.lines, ["removed a1: PR #12 text"]);
    assert!(!body_path.exists());
    assert!(list_artifacts_json(&test_tools, true).is_empty());
}

/// Missing titles, invalid kinds and terminal control bytes in titles
/// must fail as usage errors without writing `artifacts.json`.
#[test]
fn run_add_artifact_refuses_usage_errors() {
    let test_tools = make_tools_as_agent("demo-12-impl");
    let now = make_time(TEST_NOW);
    let cases = [
        AddArtifactRequest {
            source: ArtifactSource::Text("hello".to_owned()),
            title: None,
            kind: None,
            card: None,
        },
        AddArtifactRequest {
            source: ArtifactSource::Text("hello".to_owned()),
            title: Some("Note".to_owned()),
            kind: Some("bad kind!".to_owned()),
            card: None,
        },
        AddArtifactRequest {
            source: ArtifactSource::Text("hello".to_owned()),
            title: Some("Bad\x1b[31mTitle".to_owned()),
            kind: None,
            card: None,
        },
    ];

    for request in &cases {
        let error = run_add_artifact(&test_tools.tools(), request, &now).unwrap_err();
        assert!(matches!(error, HubError::Usage(_)), "{error:?}");
    }
    assert!(list_artifacts_json(&test_tools, true).is_empty());
}

/// Blank text, binary NUL files and files over 2 MB must fail as
/// `NotDone` without writing `artifacts.json`.
#[test]
fn run_add_artifact_refuses_unusable_text() {
    let test_tools = make_tools_as_agent("demo-12-impl");
    let now = make_time(TEST_NOW);
    let binary = test_tools.path().join("bin.dat");
    fs::write(&binary, b"abc\0def").unwrap();
    let oversized = write_sample_file(&test_tools, "big.txt", &"x".repeat(MAX_ARTIFACT_BYTES + 1));
    let cases = [
        AddArtifactRequest {
            source: ArtifactSource::Text("   \n".to_owned()),
            title: Some("Blank".to_owned()),
            kind: None,
            card: None,
        },
        make_file_request(binary, None),
        make_file_request(oversized, None),
    ];

    for request in &cases {
        let error = run_add_artifact(&test_tools.tools(), request, &now).unwrap_err();
        assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
    }
    assert!(list_artifacts_json(&test_tools, true).is_empty());
}

/// Concurrent `hub artifacts decide` processes sharing the same state
/// folder must serialize on `artifacts.lock` so neither hub erases the
/// other's saved approvals or rejections.
#[test]
fn run_decide_artifact_serializes_concurrent_writers() {
    let folder = TempFolder::new();
    let home = folder.path();
    let total = 20;

    // Seed 20 waiting artifacts through the CLI binary.
    for index in 1..=total {
        let file = home.join(format!("doc-{index}.md"));
        fs::write(&file, format!("# {index}\n")).unwrap();
        let file_arg = file.to_str().unwrap();
        run_hub_artifacts_bin(home, &["add", file_arg], None);
    }

    // Decide all 20 items concurrently across four OS-process threads.
    thread::scope(|scope| {
        for lane in 0..4 {
            scope.spawn(move || {
                for index in (1..=total).filter(|number| number % 4 == lane) {
                    let id = format!("a{index}");
                    let decision = if index % 2 == 1 {
                        "approved"
                    } else {
                        "rejected"
                    };
                    run_hub_artifacts_bin(home, &["decide", &id, decision], None);
                }
            });
        }
    });

    // Read every saved decision back and confirm none were lost.
    let all_json: Value =
        serde_json::from_str(&run_hub_artifacts_bin(home, &["--all", "--json"], None)).unwrap();
    let all = all_json["artifacts"].as_array().unwrap();
    assert_eq!(all.len(), total);
    for item in all {
        let id = item["id"].as_str().unwrap();
        let number: usize = id.strip_prefix('a').unwrap().parse().unwrap();
        let expected = if number % 2 == 1 {
            "approved"
        } else {
            "rejected"
        };
        assert_eq!(item["decision"]["state"], expected, "for {id}");
    }

    // Confirm no decided artifact remains in the default waiting list.
    let waiting_json: Value =
        serde_json::from_str(&run_hub_artifacts_bin(home, &["--json"], None)).unwrap();
    assert!(waiting_json["artifacts"].as_array().unwrap().is_empty());
}

/// Artifacts tied to a card that moves to done must leave the waiting
/// list so finished work never piles up in the waiting count regent
/// shows.
#[test]
fn run_list_artifacts_hides_done_card_items() {
    let test_tools = make_tools_as_agent("kanban-hub-9");
    let now = make_time(TEST_NOW);
    write_board_snapshot(
        &test_tools,
        &["DEMO-12", "DEMO-99"],
        &["DEMO-12", "DEMO-99"],
    );
    let open_plan = write_sample_file(&test_tools, "DEMO-12 Plan.md", "# Open\n");
    let done_plan = write_sample_file(&test_tools, "DEMO-99 Plan.md", "# Done\n");

    for file in [open_plan, done_plan] {
        run_add_artifact(&test_tools.tools(), &make_file_request(file, None), &now).unwrap();
    }
    write_board_snapshot(&test_tools, &["DEMO-12", "DEMO-99"], &["DEMO-12"]);
    let waiting = list_artifacts_json(&test_tools, false);
    let titles: Vec<&str> = waiting
        .iter()
        .map(|item| item["title"].as_str().unwrap())
        .collect();

    assert_eq!(titles, ["DEMO-12 Plan"]);
}

/// Passing `--card` for a done or dropped card, or any card the
/// snapshot marks finished even if `card` reports an open stage, must
/// fail naming the stage instead of saving an item `/artifacts` hides.
#[test]
fn run_add_artifact_refuses_closed_card() {
    let mut test_tools = make_tools_as_agent("kanban-hub-9");
    let now = make_time(TEST_NOW);
    test_tools.cards.card_notes.insert(
        "DEMO-99".to_owned(),
        CardNote {
            stage: Some(Stage::Done),
            ..CardNote::default()
        },
    );
    test_tools.cards.card_notes.insert(
        "DEMO-98".to_owned(),
        CardNote {
            stage: Some(Stage::Dropped),
            ..CardNote::default()
        },
    );
    test_tools.cards.card_notes.insert(
        "DEMO-96".to_owned(),
        CardNote {
            stage: Some(Stage::InReview),
            ..CardNote::default()
        },
    );
    write_board_snapshot(
        &test_tools,
        &["DEMO-12", "DEMO-96", "DEMO-97", "DEMO-98", "DEMO-99"],
        &["DEMO-12"],
    );
    let note = write_sample_file(&test_tools, "DEMO-99 Notes.md", "# Notes\n");

    // Check explicit --card refusals for done, dropped, snapshot-only and stale-snapshot closed cards.
    for (key, expected_stage) in [
        ("DEMO-99", "done"),
        ("DEMO-98", "dropped"),
        ("DEMO-97", "done or dropped"),
        ("DEMO-96", "done or dropped"),
    ] {
        let request = AddArtifactRequest {
            source: ArtifactSource::File(note.clone()),
            title: None,
            kind: None,
            card: Some(key.parse().unwrap()),
        };
        let error = run_add_artifact(&test_tools.tools(), &request, &now).unwrap_err();
        let message = error.to_string();
        assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
        assert!(message.contains(key), "{message}");
        assert!(message.contains(expected_stage), "{message}");
        assert!(message.contains("drop --card"), "{message}");
    }
    assert!(list_artifacts_json(&test_tools, true).is_empty());
}

/// Adding a file without `--card` must not infer a card key from the
/// title when `board-snapshot.json` marks that card finished, so
/// dropping `--card` leaves the item visible.
#[test]
fn run_add_artifact_skips_closed_title_card() {
    let test_tools = make_tools_as_agent("kanban-hub-9");
    let now = make_time(TEST_NOW);
    write_board_snapshot(&test_tools, &["DEMO-12", "DEMO-99"], &["DEMO-12"]);
    let note = write_sample_file(&test_tools, "DEMO-99 Notes.md", "# Notes\n");

    run_add_artifact(&test_tools.tools(), &make_file_request(note, None), &now).unwrap();
    let waiting = list_artifacts_json(&test_tools, false);

    assert_eq!(waiting.len(), 1);
    assert!(waiting[0]["card"].is_null());
}

/// Re-adding a file without `--card` after its old card closed must
/// clear the closed card, report that in the output line, and make the
/// artifact visible again.
#[test]
fn run_add_artifact_reopens_after_card_closes() {
    let test_tools = make_tools_as_agent("kanban-hub-9");
    let now = make_time(TEST_NOW);
    write_board_snapshot(&test_tools, &["DEMO-99"], &["DEMO-99"]);
    let plan = write_sample_file(&test_tools, "DEMO-99 Plan.md", "# Plan\n");

    run_add_artifact(
        &test_tools.tools(),
        &make_file_request(plan.clone(), None),
        &now,
    )
    .unwrap();
    write_board_snapshot(&test_tools, &["DEMO-99"], &[]);
    assert!(list_artifacts_json(&test_tools, false).is_empty());

    let updated =
        run_add_artifact(&test_tools.tools(), &make_file_request(plan, None), &now).unwrap();
    let waiting = list_artifacts_json(&test_tools, false);

    assert_eq!(
        updated.lines,
        ["updated a1: DEMO-99 Plan (cleared closed card DEMO-99)"]
    );
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0]["card"].is_null());
    assert!(test_tools.cards.reads.borrow().is_empty());
}

/// Prose titles like `UTF-8 notes` must not pick up a bogus card key
/// when no card with that key exists in `board-snapshot.json`.
#[test]
fn run_add_artifact_ignores_unknown_title_cards() {
    let test_tools = make_tools_as_agent("kanban-hub-9");
    let now = make_time(TEST_NOW);
    write_board_snapshot(&test_tools, &["DEMO-12"], &["DEMO-12"]);
    let utf8_note = write_sample_file(&test_tools, "UTF-8 notes.md", "# UTF-8\n");

    run_add_artifact(
        &test_tools.tools(),
        &make_file_request(utf8_note, None),
        &now,
    )
    .unwrap();
    let waiting = list_artifacts_json(&test_tools, false);

    assert_eq!(waiting.len(), 1);
    assert!(waiting[0]["card"].is_null());
}

/// Sets the modification time of `path` to `unix_seconds` past 1970.
fn set_file_mtime(path: &Path, unix_seconds: u64) {
    let stamp = SystemTime::UNIX_EPOCH + Duration::from_secs(unix_seconds);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
}

/// A rejected multi-page markdown doc must come back into the waiting
/// list once any linked sibling part page changes.
#[test]
fn run_list_artifacts_reopens_changed_part_page() {
    let test_tools = make_tools_as_agent("demo-12-docs");
    let now = make_time(TEST_NOW);

    // Create a main page and a sibling part page at an older timestamp.
    let main = write_sample_file(&test_tools, "Guide.md", "# Guide\n\n- [[Guide - UI|UI]]\n");
    let ui = write_sample_file(&test_tools, "Guide - UI.md", "# UI\n");
    set_file_mtime(&main, 1_700_000_000);
    set_file_mtime(&ui, 1_700_000_000);

    // Add and reject the doc so it leaves the waiting list.
    run_add_artifact(
        &test_tools.tools(),
        &make_file_request(main, Some("doc")),
        &now,
    )
    .unwrap();
    run_decide_artifact(
        &test_tools.tools(),
        "a1",
        ArtifactDecisionKind::Rejected,
        None,
        &now,
    )
    .unwrap();
    assert!(list_artifacts_json(&test_tools, false).is_empty());

    // Touch only the sibling part page and confirm the doc returns.
    set_file_mtime(&ui, 1_700_000_500);
    let waiting = list_artifacts_json(&test_tools, false);
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0]["id"], "a1");
}

/// Sibling part pages of a markdown doc must list in the order the main
/// page links them, not alphabetical order.
#[test]
fn run_list_artifacts_orders_linked_part_pages() {
    let test_tools = make_tools_as_agent("demo-12-docs");
    let now = make_time(TEST_NOW);
    let main = write_sample_file(
        &test_tools,
        "Guide.md",
        "# Guide\n\n- [[Guide - UI|UI]]\n- [[Guide - API|API]]\n",
    );
    write_sample_file(&test_tools, "Guide - API.md", "# API\n");
    write_sample_file(&test_tools, "Guide - UI.md", "# UI\n");

    run_add_artifact(
        &test_tools.tools(),
        &make_file_request(main, Some("doc")),
        &now,
    )
    .unwrap();
    let waiting = list_artifacts_json(&test_tools, false);
    let part_titles: Vec<&str> = waiting[0]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["title"].as_str().unwrap())
        .collect();

    assert_eq!(part_titles, ["UI", "API"]);
}

/// Approved entries older than 30 days must be pruned along with their
/// stored stdin body files on the next write, while rejected entries of
/// the same age must stay so later edits can reopen them.
#[test]
fn run_add_artifact_prunes_old_approved_only() {
    let test_tools = make_tools_as_agent("kanban-hub-9");
    let start = make_time(TEST_NOW);
    let later = make_time("2027-02-01T10:00:00+00:00[UTC]");

    // Add two stored stdin artifacts and save their body file paths.
    run_add_artifact(
        &test_tools.tools(),
        &AddArtifactRequest {
            source: ArtifactSource::Text("Old approved diff\n".to_owned()),
            title: Some("Approved diff".to_owned()),
            kind: Some("diff".to_owned()),
            card: None,
        },
        &start,
    )
    .unwrap();
    run_add_artifact(
        &test_tools.tools(),
        &AddArtifactRequest {
            source: ArtifactSource::Text("Old rejected diff\n".to_owned()),
            title: Some("Rejected diff".to_owned()),
            kind: Some("diff".to_owned()),
            card: None,
        },
        &start,
    )
    .unwrap();
    let initial = list_artifacts_json(&test_tools, true);
    let approved_body = PathBuf::from(
        initial.iter().find(|item| item["id"] == "a1").unwrap()["path"]
            .as_str()
            .unwrap(),
    );
    let rejected_body = PathBuf::from(
        initial.iter().find(|item| item["id"] == "a2").unwrap()["path"]
            .as_str()
            .unwrap(),
    );

    // Approve a1 and reject a2 at day 0.
    run_decide_artifact(
        &test_tools.tools(),
        "a1",
        ArtifactDecisionKind::Approved,
        None,
        &start,
    )
    .unwrap();
    run_decide_artifact(
        &test_tools.tools(),
        "a2",
        ArtifactDecisionKind::Rejected,
        None,
        &start,
    )
    .unwrap();

    // Add a fresh artifact 31 days later to trigger pruning.
    run_add_artifact(
        &test_tools.tools(),
        &AddArtifactRequest {
            source: ArtifactSource::Text("Fresh plan\n".to_owned()),
            title: Some("Fresh plan".to_owned()),
            kind: Some("plan".to_owned()),
            card: None,
        },
        &later,
    )
    .unwrap();

    // Confirm a1 and its body are gone while a2 and a3 remain intact.
    let remaining = list_artifacts_json(&test_tools, true);
    let ids: Vec<&str> = remaining
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert!(!ids.contains(&"a1"), "{ids:?}");
    assert!(ids.contains(&"a2"), "{ids:?}");
    assert!(ids.contains(&"a3"), "{ids:?}");
    assert!(!approved_body.exists());
    assert!(rejected_body.exists());
}
