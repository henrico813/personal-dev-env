//! Tests of `hub gate`. Each test runs a step on a real repository from
//! `make_card_repo`, whose linked worktree `card-wt` belongs to
//! DEMO-KB-001.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use hub::decisions::asking::run_answer;
use hub::external::cards::{CardNote, Stage};
use hub::external::herdr::AgentStatus;
use hub::gate::{
    PromoteCall, VerifyCall, print_gate_rules, promote_card, record_review, reset_rounds,
    verify_gate,
};
use hub::messages::reports::{ReportRequest, run_report};
use hub::shared::HubError;
use serde_json::{Value, json};

use crate::commands::decisions::make_item;
use crate::common::{TestTools, make_agent, make_card_repo, make_time, read_events, run_git};

const KEY: &str = "DEMO-KB-001";

/// The signal number of SIGTERM, which the stop flag holds once caught.
const SIGTERM: usize = 15;

/// Test tools whose own pane holds the worker `demo-kb-001-fix`, with
/// DEMO-KB-001 active in the project DevEnv.
fn make_gate_tools() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("demo-kb-001-fix", AgentStatus::Working));
    test_tools.own_pane = Some("w1:demo-kb-001-fix".to_owned());
    test_tools
        .cards
        .stages
        .insert(KEY.to_owned(), Stage::Active);
    let note = CardNote {
        project: "DevEnv".to_owned(),
        stage: Some(Stage::Active),
        ..CardNote::default()
    };
    test_tools.cards.card_notes.insert(KEY.to_owned(), note);
    test_tools
}

/// A factory file whose DevEnv profile runs CHECKS with TIMEOUT. It
/// also holds a `[queue]` table and a project whose `checks` is a
/// number, which the DevEnv read must ignore.
fn write_profile(test_tools: &TestTools, checks: &[&str], timeout: &str) -> PathBuf {
    let path = test_tools.path().join("hub-factory.toml");
    let list: Vec<String> = checks.iter().map(|check| format!("{check:?}")).collect();
    let text = format!(
        "[queue]\nlimit = 3\n\n[project.Other]\nchecks = 7\n\n\
         [project.DevEnv]\nchecks = [{}]\ncheck_timeout = \"{timeout}\"\n",
        list.join(", ")
    );
    fs::write(&path, text).unwrap();
    path
}

/// The card repository's main checkout and its linked worktree.
fn make_repo(test_tools: &TestTools) -> (PathBuf, PathBuf) {
    let folder = test_tools.path().join("repo");
    let main = make_card_repo(&folder);
    (main, folder.join("card-wt"))
}

/// Runs `verify_gate` for DEMO-KB-001 in FOLDER at 22:14.
fn run_verify(
    test_tools: &TestTools,
    folder: &Path,
    factory_file: &Path,
    stop: &AtomicUsize,
) -> Result<Vec<String>, HubError> {
    let key = KEY.parse().unwrap();
    let call = VerifyCall {
        key: &key,
        folder,
        factory_file,
        now: make_time("2026-11-11T22:14:00+00:00[UTC]").timestamp(),
        stop,
    };
    verify_gate(&test_tools.tools(), &test_tools.run(), &call).map(|outcome| outcome.lines)
}

/// Returns the text of a `NotDone` refusal, and fails on anything else.
fn read_refusal(result: Result<Vec<String>, HubError>) -> String {
    match result {
        Err(HubError::NotDone(text)) => text,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// The path of KEY's gate record in the state folder.
fn find_record_path(test_tools: &TestTools, key: &str) -> PathBuf {
    test_tools
        .state_folder()
        .join(format!("hub/gates/{key}.json"))
}

/// KEY's gate record as JSON, or `None` when the card has none.
fn read_record(test_tools: &TestTools, key: &str) -> Option<Value> {
    let text = fs::read_to_string(find_record_path(test_tools, key)).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

/// Saves RECORD as KEY's gate record, as an earlier step would have.
fn write_record(test_tools: &TestTools, key: &str, record: &Value) {
    let path = find_record_path(test_tools, key);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, record.to_string()).unwrap();
}

/// Returns the one line git prints for ARGS in FOLDER.
fn read_git_line(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Makes NAME the session that runs the next step, such as a reviewer
/// launched beside the worker.
fn act_as(test_tools: &mut TestTools, name: &str) {
    test_tools
        .herdr
        .agents
        .push(make_agent(name, AgentStatus::Working));
    test_tools.own_pane = Some(format!("w1:{name}"));
}

/// Verifies DEMO-KB-001 with one passing check, and returns the
/// worktree and its `HEAD` commit.
fn verify_card(test_tools: &TestTools) -> (PathBuf, String) {
    let (_, worktree) = make_repo(test_tools);
    let factory = write_profile(test_tools, &["true"], "30s");
    run_verify(test_tools, &worktree, &factory, &AtomicUsize::new(0)).unwrap();
    let commit = read_git_line(&worktree, &["rev-parse", "HEAD"]);
    (worktree, commit)
}

/// Logs a report from NAME at 22:MINUTE whose review block is REVIEW,
/// as `hub report` would.
fn log_review_report(test_tools: &TestTools, name: &str, review: Value, dirty: bool, minute: u32) {
    let event = json!({
        "at": format!("2026-11-11T22:{minute:02}:00Z"),
        "event": "report_recorded",
        "name": name,
        "review": review,
        "dirty": dirty,
    });
    append_log_line(test_tools, &event);
}

/// Logs a report from NAME at 22:MINUTE with no review block, as a
/// worker's progress report.
fn log_plain_report(test_tools: &TestTools, name: &str, minute: u32) {
    let event = json!({
        "at": format!("2026-11-11T22:{minute:02}:00Z"),
        "event": "report_recorded",
        "name": name,
    });
    append_log_line(test_tools, &event);
}

/// Appends EVENT to the run's `events.jsonl`.
fn append_log_line(test_tools: &TestTools, event: &Value) {
    let path = test_tools.run_path().join("events.jsonl");
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(log, "{event}").unwrap();
}

/// A review block with VERDICT on COMMIT and the counts `p0` 0 and
/// `p1` P1.
fn make_review(verdict: &str, commit: &str, p1: u32) -> Value {
    json!({"verdict": verdict, "commit": commit, "p0": 0, "p1": p1})
}

/// Runs `record_review` for DEMO-KB-001 at 22:40.
fn run_review(test_tools: &TestTools) -> Result<Vec<String>, HubError> {
    let key = KEY.parse().unwrap();
    let now = make_time("2026-11-11T22:40:00+00:00[UTC]").timestamp();
    record_review(&test_tools.tools(), &test_tools.run(), &key, now).map(|outcome| outcome.lines)
}

/// Verifies DEMO-KB-001 and saves an approval of its `HEAD` by the
/// reviewer `demo-kb-001-review-1`, so promote has no rule to refuse.
/// Returns the worktree and the factory file.
fn pass_gate(test_tools: &mut TestTools) -> (PathBuf, PathBuf) {
    let (worktree, commit) = verify_card(test_tools);
    act_as(test_tools, "demo-kb-001-review-1");
    let review = make_review("approved", &commit, 0);
    log_review_report(test_tools, "demo-kb-001-review-1", review, false, 20);
    run_review(test_tools).unwrap();
    (worktree, test_tools.path().join("hub-factory.toml"))
}

/// Runs `promote_card` for DEMO-KB-001 at 22:50, with the user's
/// OVERRIDE reason when it is set.
fn run_promote(
    test_tools: &TestTools,
    factory_file: &Path,
    override_reason: Option<&str>,
) -> Result<Vec<String>, HubError> {
    let key = KEY.parse().unwrap();
    let call = PromoteCall {
        key: &key,
        factory_file,
        now: make_time("2026-11-11T22:50:00+00:00[UTC]").timestamp(),
        override_reason,
        why: None,
    };
    promote_card(&test_tools.tools(), &test_tools.run(), &call).map(|outcome| outcome.lines)
}

/// Adds a commit with one new file to WORKTREE, as a fix after review.
fn commit_file(worktree: &Path, name: &str) {
    fs::write(worktree.join(name), "later\n").unwrap();
    run_git(worktree, &["add", name]);
    run_git(worktree, &["commit", "-q", "-m", "Later"]);
}

/// The keys of each move to in-review, in call order.
fn list_review_moves(test_tools: &TestTools) -> Vec<String> {
    let moves = test_tools.cards.review_moves.borrow();
    moves.iter().map(|(key, _)| key.clone()).collect()
}

/// The events of one kind in the run's log.
fn count_events(test_tools: &TestTools, kind: &str) -> usize {
    let events = read_events(&test_tools.run_path());
    events.iter().filter(|event| event["event"] == kind).count()
}

/// A pass is what promote later compares with `HEAD`, so it must name
/// the tree the checks ran on, and print one line per check.
#[test]
fn verify_gate_records_checks_on_head_tree() {
    let test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let factory = write_profile(&test_tools, &["true", "echo checked"], "30s");
    let tree = read_git_line(&worktree, &["rev-parse", "HEAD^{tree}"]);
    let commit = read_git_line(&worktree, &["rev-parse", "HEAD"]);

    let lines = run_verify(&test_tools, &worktree, &factory, &AtomicUsize::new(0)).unwrap();

    let verified = format!("DEMO-KB-001 verified {}", &tree[..12]);
    assert_eq!(lines, ["ok true", "ok echo checked", verified.as_str()]);
    let verify = &read_record(&test_tools, KEY).unwrap()["verify"];
    assert_eq!(verify["tree_hash"], tree);
    assert_eq!(verify["commit_sha"], commit);
    assert_eq!(verify["passed"], true);
    let checks = json!([{"cmd": "true", "exit": 0}, {"cmd": "echo checked", "exit": 0}]);
    assert_eq!(verify["checks"], checks);
    let log = test_tools.state_folder().join("hub/gates/DEMO-KB-001.log");
    assert!(fs::read_to_string(log).unwrap().contains("checked"));
    let events = read_events(&test_tools.run_path());
    let ran: Vec<&Value> = events
        .iter()
        .filter(|event| event["event"] == "checks_ran")
        .collect();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0]["passed"], true);
}

/// Every verify makes its caller a worker, so a session that took the
/// card over, or a reviewer that fixed it, can never approve it.
#[test]
fn verify_gate_adds_caller_to_workers() {
    let test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let factory = write_profile(&test_tools, &["true"], "30s");

    run_verify(&test_tools, &worktree, &factory, &AtomicUsize::new(0)).unwrap();
    let first = read_record(&test_tools, KEY).unwrap();
    write_record(&test_tools, KEY, &json!({"workers": ["demo-kb-001-old"]}));
    run_verify(&test_tools, &worktree, &factory, &AtomicUsize::new(0)).unwrap();
    let second = read_record(&test_tools, KEY).unwrap();

    assert_eq!(first["workers"], json!(["demo-kb-001-fix"]));
    assert_eq!(
        second["workers"],
        json!(["demo-kb-001-old", "demo-kb-001-fix"])
    );
}

/// A file the commit lacks is not in the tree the gate compares, so a
/// worktree with one must not pass.
#[test]
fn verify_gate_refuses_dirty_worktree() {
    let test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let factory = write_profile(&test_tools, &["true"], "30s");
    fs::write(worktree.join("new.txt"), "not committed\n").unwrap();

    let refusal = read_refusal(run_verify(
        &test_tools,
        &worktree,
        &factory,
        &AtomicUsize::new(0),
    ));

    assert_eq!(
        refusal,
        "DEMO-KB-001 gate.clean\nworktree has unsaved changes\ncommit, then run it again"
    );
    assert_eq!(read_record(&test_tools, KEY), None);
}

/// The main checkout holds other cards' work, and a second worktree
/// would let checks pass on files promote never reads. Once the first
/// worktree is removed, the second may take over, or the card could
/// never pass again.
#[test]
fn verify_gate_refuses_wrong_folder() {
    let test_tools = make_gate_tools();
    let (main, worktree) = make_repo(&test_tools);
    let factory = write_profile(&test_tools, &["true"], "30s");
    let second = test_tools.path().join("repo/second-wt");
    run_git(
        &main,
        &[
            "worktree",
            "add",
            "-b",
            "feat/demo-kb-001-two",
            "../second-wt",
        ],
    );

    let in_main = read_refusal(run_verify(
        &test_tools,
        &main,
        &factory,
        &AtomicUsize::new(0),
    ));
    run_verify(&test_tools, &worktree, &factory, &AtomicUsize::new(0)).unwrap();
    let in_second = read_refusal(run_verify(
        &test_tools,
        &second,
        &factory,
        &AtomicUsize::new(0),
    ));
    fs::remove_dir_all(&worktree).unwrap();
    let after_removal = run_verify(&test_tools, &second, &factory, &AtomicUsize::new(0));

    assert_eq!(
        in_main,
        "DEMO-KB-001 verify refused\nnot in a worktree\nrun it in the card's worktree"
    );
    assert!(in_second.starts_with("DEMO-KB-001 verify refused\ngated on another worktree\n"));
    assert!(in_second.ends_with("\nrun hub gate verify there"));
    assert!(after_removal.is_ok(), "{after_removal:?}");
}

/// Only a missing file or a missing `checks` key turns the gate off. A
/// broken profile must refuse, or a typo would wave every card through.
#[test]
fn verify_gate_refuses_empty_or_broken_profile() {
    let test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let empty = write_profile(&test_tools, &[], "30s");
    let empty_refusal = read_refusal(run_verify(
        &test_tools,
        &worktree,
        &empty,
        &AtomicUsize::new(0),
    ));
    let broken = test_tools.path().join("broken.toml");
    fs::write(&broken, "[project.DevEnv\nchecks = [\n").unwrap();

    let broken_refusal = read_refusal(run_verify(
        &test_tools,
        &worktree,
        &broken,
        &AtomicUsize::new(0),
    ));

    let empty_lines: Vec<&str> = empty_refusal.lines().collect();
    assert_eq!(
        empty_lines[..2],
        ["DEMO-KB-001 verify refused", "checks is empty for DevEnv"]
    );
    let broken_lines: Vec<&str> = broken_refusal.lines().collect();
    assert_eq!(
        broken_lines[..2],
        ["DEMO-KB-001 verify refused", "check profile does not parse"]
    );
    assert!(!test_tools.state_folder().join("hub/gates").exists());
}

/// Every check runs, so the log shows every failure at once, and one
/// failed check fails the gate even when a later one passes. A check
/// that a signal killed, as the kernel kills one out of memory, fails
/// with 128 plus the signal's number and never counts as exit 0.
#[test]
fn verify_gate_fails_killed_check_runs_rest() {
    let test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let factory = write_profile(&test_tools, &["kill -KILL $$", "echo second ran"], "30s");

    let refusal = read_refusal(run_verify(
        &test_tools,
        &worktree,
        &factory,
        &AtomicUsize::new(0),
    ));

    let log = test_tools.state_folder().join("hub/gates/DEMO-KB-001.log");
    let expected = format!(
        "DEMO-KB-001 gate.checks\n1 of 2 checks failed\n{}",
        log.display()
    );
    assert_eq!(refusal, expected);
    let verify = &read_record(&test_tools, KEY).unwrap()["verify"];
    assert_eq!(verify["passed"], false);
    let checks = json!([
        {"cmd": "kill -KILL $$", "exit": 137},
        {"cmd": "echo second ran", "exit": 0},
    ]);
    assert_eq!(verify["checks"], checks);
    assert!(fs::read_to_string(log).unwrap().contains("second ran"));
}

/// A check that hangs must not hold the worker for good, and a child it
/// started must not live on after the check is stopped.
#[test]
fn verify_gate_stops_check_group_at_timeout() {
    let test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let pid_file = test_tools.path().join("child.pid");
    let check = format!("sleep 60 & echo $! > '{}'; wait", pid_file.display());
    let factory = write_profile(&test_tools, &[check.as_str()], "1s");
    let started = Instant::now();

    let refusal = read_refusal(run_verify(
        &test_tools,
        &worktree,
        &factory,
        &AtomicUsize::new(0),
    ));

    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(refusal.starts_with("DEMO-KB-001 gate.checks\n1 of 1 checks failed\n"));
    let verify = &read_record(&test_tools, KEY).unwrap()["verify"];
    assert_eq!(verify["passed"], false);
    assert_eq!(verify["checks"][0]["exit"], 124);
    let pid = fs::read_to_string(&pid_file).unwrap().trim().to_owned();
    assert!(wait_for_process_end(&pid), "child {pid} still runs");
}

/// Waits up to five seconds for process PID to end, since init reaps
/// an orphan a moment after it dies.
fn wait_for_process_end(pid: &str) -> bool {
    for _ in 0..50 {
        let status = Command::new("kill").args(["-0", pid]).status().unwrap();
        if !status.success() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

/// A caught signal ends verify with exit 1, stops the check's whole
/// group and saves no pass, so an interrupted run never counts as
/// checked and leaves no child of the check running.
#[test]
fn verify_gate_stops_checks_on_caught_signal() {
    let test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let pid_file = test_tools.path().join("child.pid");
    let check = format!("sleep 60 & echo $! > '{}'; wait", pid_file.display());
    let factory = write_profile(&test_tools, &[check.as_str()], "60s");
    let stop = AtomicUsize::new(0);
    let started = Instant::now();

    // A second thread plays the signal handler once the check's child runs.
    let result = thread::scope(|scope| {
        scope.spawn(|| {
            wait_for_file(&pid_file);
            stop.store(SIGTERM, Ordering::Relaxed);
        });
        run_verify(&test_tools, &worktree, &factory, &stop)
    });

    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(
        matches!(result, Err(HubError::Exited { code: 1, .. })),
        "{result:?}"
    );
    assert_eq!(
        read_record(&test_tools, KEY).unwrap()["verify"],
        Value::Null
    );
    let pid = fs::read_to_string(&pid_file).unwrap().trim().to_owned();
    assert!(wait_for_process_end(&pid), "child {pid} still runs");
}

/// Waits up to five seconds for PATH to appear, as a check writes it
/// once its child runs.
fn wait_for_file(path: &Path) {
    for _ in 0..250 {
        if path.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// A check that commits, or one that writes a file such as a formatter
/// run without `--check`, leaves files no check ran on, so the run must
/// not count as a pass.
#[test]
fn verify_gate_refuses_pass_when_files_change() {
    let commit = "git -c user.name=Test -c user.email=test@example.com \
                  -c commit.gpgsign=false commit -q --allow-empty -m moved";
    for (id, check) in [("commits", commit), ("writes-file", "echo x > made.txt")] {
        let test_tools = make_gate_tools();
        let (_, worktree) = make_repo(&test_tools);
        let factory = write_profile(&test_tools, &[check], "30s");
        let first = read_git_line(&worktree, &["rev-parse", "HEAD"]);

        let refusal = read_refusal(run_verify(
            &test_tools,
            &worktree,
            &factory,
            &AtomicUsize::new(0),
        ));

        assert_eq!(
            refusal,
            "DEMO-KB-001 gate.checks\nfiles changed during the checks\ncommit, then run it again",
            "{id}"
        );
        let verify = &read_record(&test_tools, KEY).unwrap()["verify"];
        assert_eq!(verify["passed"], false, "{id}");
        assert_eq!(verify["commit_sha"], first, "{id}");
    }
}

/// A report or an answer during a long check writes the record too;
/// verify's save must keep what they wrote.
#[test]
fn verify_gate_keeps_fields_written_during_checks() {
    let test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let written = json!({
        "workers": ["demo-kb-001-fix", "demo-kb-001-two"],
        "answered_at": "2026-11-11T22:10:00Z",
    });
    let source = test_tools.path().join("written.json");
    fs::write(&source, written.to_string()).unwrap();
    let record_path = find_record_path(&test_tools, KEY);
    let check = format!("cp '{}' '{}'", source.display(), record_path.display());
    let factory = write_profile(&test_tools, &[check.as_str()], "30s");

    run_verify(&test_tools, &worktree, &factory, &AtomicUsize::new(0)).unwrap();

    let record = read_record(&test_tools, KEY).unwrap();
    assert_eq!(
        record["workers"],
        json!(["demo-kb-001-fix", "demo-kb-001-two"])
    );
    assert_eq!(record["answered_at"], "2026-11-11T22:10:00Z");
    assert_eq!(record["verify"]["passed"], true);
}

/// Records and check logs of done and dropped cards go, so the folder
/// does not grow; a card still in work keeps both, and so does a card
/// the list lacks.
#[test]
fn verify_gate_removes_only_finished_cards_records() {
    let mut test_tools = make_gate_tools();
    let (_, worktree) = make_repo(&test_tools);
    let factory = write_profile(&test_tools, &["true"], "30s");
    let stages = [
        ("DEMO-KB-002", Stage::InReview),
        ("DEMO-KB-003", Stage::Blocked),
        ("DEMO-KB-004", Stage::Todo),
        ("DEMO-KB-005", Stage::Done),
        ("DEMO-KB-006", Stage::Dropped),
    ];
    for (key, stage) in stages {
        test_tools.cards.stages.insert(key.to_owned(), stage);
    }
    let log_path = |key: &str| find_record_path(&test_tools, key).with_extension("log");
    for key in [
        "DEMO-KB-002",
        "DEMO-KB-003",
        "DEMO-KB-004",
        "DEMO-KB-005",
        "DEMO-KB-006",
        "DEMO-KB-007",
    ] {
        write_record(&test_tools, key, &json!({"workers": ["someone"]}));
        fs::write(log_path(key), "ok\n").unwrap();
    }

    run_verify(&test_tools, &worktree, &factory, &AtomicUsize::new(0)).unwrap();
    let kept: Vec<bool> = (2..=7)
        .map(|number| read_record(&test_tools, &format!("DEMO-KB-00{number}")).is_some())
        .collect();
    let logs_kept: Vec<bool> = (2..=7)
        .map(|number| log_path(&format!("DEMO-KB-00{number}")).exists())
        .collect();

    assert_eq!(kept, [true, true, true, false, false, true]);
    assert_eq!(logs_kept, kept);
    assert!(read_record(&test_tools, KEY).is_some());
    assert!(test_tools.state_folder().join("hub/gates/lock").exists());
}

/// A worker that approves its own code would make the review worth
/// nothing, so the gate must refuse it.
#[test]
fn record_review_refuses_worker_session() {
    let test_tools = make_gate_tools();
    let (_, commit) = verify_card(&test_tools);
    log_review_report(
        &test_tools,
        "demo-kb-001-fix",
        make_review("approved", &commit, 0),
        false,
        20,
    );

    let refusal = read_refusal(run_review(&test_tools));

    let expected =
        "DEMO-KB-001 gate.reviewer\nreviewer is the worker\nstart a separate review session";
    assert_eq!(refusal, expected);
    assert_eq!(
        read_record(&test_tools, KEY).unwrap()["review"],
        Value::Null
    );
}

/// A reviewer the worker launched sends its verdict through `hub
/// report`; that path must reach the record, or no card ever passes.
#[test]
fn record_review_accepts_launched_reviewer() {
    let mut test_tools = make_gate_tools();
    let (worktree, commit) = verify_card(&test_tools);
    act_as(&mut test_tools, "demo-kb-001-review-1");
    let text = format!(
        "---\nstatus: checkpoint\nreview: {{ verdict: approved, commit: \"{commit}\" }}\n---\nLooks right.\n"
    );
    let request = ReportRequest {
        text,
        raw: false,
        folder: worktree.clone(),
    };
    run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time("2026-11-11T22:20:00+00:00[UTC]"),
    )
    .unwrap();

    let lines = run_review(&test_tools).unwrap();

    let tree = read_git_line(&worktree, &["rev-parse", "HEAD^{tree}"]);
    let on_tree = format!("approved on {}", &tree[..12]);
    assert_eq!(lines, ["DEMO-KB-001 review saved", on_tree.as_str()]);
    let review = &read_record(&test_tools, KEY).unwrap()["review"];
    assert_eq!(review["session"], "demo-kb-001-review-1");
    assert_eq!(review["tree_hash"], tree);
    assert_eq!(count_events(&test_tools, "review_recorded"), 1);
}

/// The review counts for the commit it names, so a commit made after
/// the review starts must not borrow its verdict.
#[test]
fn record_review_reads_tree_of_named_commit() {
    let mut test_tools = make_gate_tools();
    let (worktree, reviewed) = verify_card(&test_tools);
    let reviewed_tree = read_git_line(&worktree, &["rev-parse", "HEAD^{tree}"]);
    fs::write(worktree.join("later.txt"), "later\n").unwrap();
    run_git(&worktree, &["add", "later.txt"]);
    run_git(&worktree, &["commit", "-q", "-m", "Later"]);
    act_as(&mut test_tools, "demo-kb-001-review-1");
    log_review_report(
        &test_tools,
        "demo-kb-001-review-1",
        make_review("approved", &reviewed, 0),
        false,
        20,
    );

    run_review(&test_tools).unwrap();

    let review = &read_record(&test_tools, KEY).unwrap()["review"];
    assert_eq!(review["commit"], reviewed);
    assert_eq!(review["tree_hash"], reviewed_tree);
}

/// Only a full ID names one commit for sure, and a value such as `-x`
/// must never reach git as a flag. A full ID the worktree lacks is
/// refused too.
#[test]
fn record_review_refuses_short_or_unknown_commits() {
    let mut test_tools = make_gate_tools();
    let (_, commit) = verify_card(&test_tools);
    act_as(&mut test_tools, "demo-kb-001-review-1");
    let short = commit[..12].to_owned();
    let names = [
        json!(null),
        json!("HEAD"),
        json!("main"),
        json!(short),
        json!("-x"),
    ];

    let mut refusals = Vec::new();
    for (minute, name) in (20..).zip(names) {
        let review = json!({"verdict": "approved", "commit": name});
        log_review_report(&test_tools, "demo-kb-001-review-1", review, false, minute);
        refusals.push(read_refusal(run_review(&test_tools)));
    }
    log_review_report(
        &test_tools,
        "demo-kb-001-review-1",
        make_review("approved", &"a".repeat(40), 0),
        false,
        30,
    );
    let missing = read_refusal(run_review(&test_tools));

    for refusal in refusals {
        assert!(
            refusal.contains("review names no full commit ID"),
            "{refusal}"
        );
    }
    assert!(
        missing.contains("reviewed commit not in the card's worktree"),
        "{missing}"
    );
    assert_eq!(
        read_record(&test_tools, KEY).unwrap()["review"],
        Value::Null
    );
}

/// A review before any verify would approve code no check ran on, and
/// it must not make a record that a later verify then trusts.
#[test]
fn record_review_refuses_card_without_verify() {
    let mut test_tools = make_gate_tools();
    act_as(&mut test_tools, "demo-kb-001-review-1");
    log_review_report(
        &test_tools,
        "demo-kb-001-review-1",
        make_review("approved", &"a".repeat(40), 0),
        false,
        20,
    );

    let without_record = read_refusal(run_review(&test_tools));
    let made = read_record(&test_tools, KEY).is_some();
    write_record(&test_tools, KEY, &json!({"workers": ["demo-kb-001-fix"]}));
    let without_verify = read_refusal(run_review(&test_tools));

    assert!(without_record.contains("no verify yet"), "{without_record}");
    assert!(!made);
    assert!(without_verify.contains("no verify yet"), "{without_verify}");
}

/// A report sent from uncommitted changes reviewed files no commit
/// holds, so its verdict must not count.
#[test]
fn record_review_refuses_dirty_review_report() {
    let mut test_tools = make_gate_tools();
    let (_, commit) = verify_card(&test_tools);
    act_as(&mut test_tools, "demo-kb-001-review-1");
    log_review_report(
        &test_tools,
        "demo-kb-001-review-1",
        make_review("approved", &commit, 0),
        true,
        20,
    );

    let refusal = read_refusal(run_review(&test_tools));

    assert!(
        refusal.contains("review came from unsaved changes"),
        "{refusal}"
    );
}

/// The fix loop ends at the second change request. An approval or a
/// blocked review in between must not count a round.
#[test]
fn record_review_stops_loop_at_second_request() {
    let mut test_tools = make_gate_tools();
    let (_, commit) = verify_card(&test_tools);
    let verdicts = [
        ("changes_requested", 1),
        ("approved", 2),
        ("blocked", 3),
        ("changes_requested", 4),
    ];

    let mut outputs = Vec::new();
    for (session, (verdict, p1)) in (1..).zip(verdicts) {
        let name = format!("demo-kb-001-review-{session}");
        act_as(&mut test_tools, &name);
        log_review_report(
            &test_tools,
            &name,
            make_review(verdict, &commit, p1),
            false,
            20 + session,
        );
        let lines = run_review(&test_tools).unwrap();
        let rounds = read_record(&test_tools, KEY).unwrap()["correction_rounds"].clone();
        outputs.push((
            lines.len(),
            rounds,
            count_events(&test_tools, "correction_limit_reached"),
        ));
    }

    assert_eq!(outputs[0], (2, json!(1), 0));
    assert_eq!(outputs[1], (2, json!(1), 0));
    assert_eq!(outputs[2], (2, json!(1), 0));
    assert_eq!(outputs[3], (3, json!(2), 1));
}

/// A reviewer may run `hub gate review` twice for one report; the
/// second run must not count another round.
#[test]
fn record_review_counts_one_report_once() {
    let mut test_tools = make_gate_tools();
    let (_, commit) = verify_card(&test_tools);
    act_as(&mut test_tools, "demo-kb-001-review-1");
    log_review_report(
        &test_tools,
        "demo-kb-001-review-1",
        make_review("changes_requested", &commit, 1),
        false,
        20,
    );

    run_review(&test_tools).unwrap();
    let repeat = run_review(&test_tools).unwrap();

    assert_eq!(repeat, ["DEMO-KB-001 review already recorded"]);
    assert_eq!(
        read_record(&test_tools, KEY).unwrap()["correction_rounds"],
        1
    );
    assert_eq!(count_events(&test_tools, "review_recorded"), 1);
}

/// An older report must not replace a newer review. A reviewer that
/// runs `hub gate review` again after another reviewer approved would
/// otherwise undo the approval and count a round.
#[test]
fn record_review_ignores_older_report() {
    let mut test_tools = make_gate_tools();
    let (_, commit) = verify_card(&test_tools);
    act_as(&mut test_tools, "demo-kb-001-review-1");
    log_review_report(
        &test_tools,
        "demo-kb-001-review-1",
        make_review("changes_requested", &commit, 1),
        false,
        20,
    );
    run_review(&test_tools).unwrap();
    act_as(&mut test_tools, "demo-kb-001-review-2");
    log_review_report(
        &test_tools,
        "demo-kb-001-review-2",
        make_review("approved", &commit, 0),
        false,
        21,
    );
    run_review(&test_tools).unwrap();
    test_tools.own_pane = Some("w1:demo-kb-001-review-1".to_owned());

    let lines = run_review(&test_tools).unwrap();

    assert_eq!(lines, ["DEMO-KB-001 review already recorded"]);
    let record = read_record(&test_tools, KEY).unwrap();
    assert_eq!(record["review"]["session"], "demo-kb-001-review-2");
    assert_eq!(record["correction_rounds"], 1);
}

/// A change request on the tree an earlier review saw, with the same
/// counts, means the fix changed nothing, so the loop ends early.
#[test]
fn record_review_stops_loop_without_progress() {
    let mut test_tools = make_gate_tools();
    let (_, commit) = verify_card(&test_tools);
    act_as(&mut test_tools, "demo-kb-001-review-1");
    log_review_report(
        &test_tools,
        "demo-kb-001-review-1",
        make_review("approved", &commit, 1),
        false,
        20,
    );
    run_review(&test_tools).unwrap();
    act_as(&mut test_tools, "demo-kb-001-review-2");
    log_review_report(
        &test_tools,
        "demo-kb-001-review-2",
        make_review("changes_requested", &commit, 1),
        false,
        21,
    );

    let lines = run_review(&test_tools).unwrap();

    assert_eq!(
        lines.last().map(String::as_str),
        Some("correction limit reached")
    );
    assert_eq!(
        read_record(&test_tools, KEY).unwrap()["correction_rounds"],
        1
    );
}

/// The gate's one job is to move a card whose checks and review saw
/// the tree its worktree holds. Promote reads that tree in the
/// record's worktree, never in the folder it runs in.
#[test]
fn promote_card_moves_card_after_matching_gate() {
    let mut test_tools = make_gate_tools();
    let (worktree, factory) = pass_gate(&mut test_tools);

    let lines = run_promote(&test_tools, &factory, None).unwrap();

    assert_eq!(lines, ["DEMO-KB-001 moved to in-review"]);
    assert_eq!(list_review_moves(&test_tools), [KEY]);
    let tree = read_git_line(&worktree, &["rev-parse", "HEAD^{tree}"]);
    let events = read_events(&test_tools.run_path());
    let promoted: Vec<&Value> = events
        .iter()
        .filter(|event| event["event"] == "card_promoted")
        .collect();
    assert_eq!(promoted.len(), 1);
    assert_eq!(promoted[0]["tree_hash"], tree);
}

/// An auto run's card passes the in-review limit only through `--why`,
/// so promote must hand the reason to `card move` as it was given.
#[test]
fn promote_card_passes_why_to_card_move() {
    let mut test_tools = make_gate_tools();
    let (_, factory) = pass_gate(&mut test_tools);
    let key = KEY.parse().unwrap();
    let call = PromoteCall {
        key: &key,
        factory_file: &factory,
        now: make_time("2026-11-11T22:50:00+00:00[UTC]").timestamp(),
        override_reason: None,
        why: Some("the run approved this card"),
    };

    promote_card(&test_tools.tools(), &test_tools.run(), &call).unwrap();

    let moves = test_tools.cards.review_moves.borrow();
    let expected = (
        KEY.to_owned(),
        Some("the run approved this card".to_owned()),
    );
    assert_eq!(*moves, [expected]);
}

/// A move that `card` refuses, such as at its stage limit, must say
/// the gate stays passed and log no promotion, or the run's events
/// show a card in review that never moved.
#[test]
fn promote_card_reports_refused_move() {
    let mut test_tools = make_gate_tools();
    let (_, factory) = pass_gate(&mut test_tools);
    test_tools.cards.move_error = Some("in-review is full".to_owned());

    let refused = run_promote(&test_tools, &factory, None).unwrap_err();

    assert_eq!(refused.exit_code(), 3);
    assert_eq!(
        refused.to_string(),
        "DEMO-KB-001 promote refused\nin-review is full\nthe gate stays passed; promote again"
    );
    assert_eq!(count_events(&test_tools, "card_promoted"), 0);
}

/// A commit after the checks must not reach review on their pass, and
/// new checks alone must not borrow the old tree's approval. Each
/// refusal exits 3, which tells a script the gate refused.
#[test]
fn promote_card_refuses_after_new_commit() {
    let mut test_tools = make_gate_tools();
    let (worktree, factory) = pass_gate(&mut test_tools);
    commit_file(&worktree, "later.txt");

    let after_commit = run_promote(&test_tools, &factory, None).unwrap_err();
    test_tools.own_pane = Some("w1:demo-kb-001-fix".to_owned());
    run_verify(&test_tools, &worktree, &factory, &AtomicUsize::new(0)).unwrap();
    let after_verify = run_promote(&test_tools, &factory, None).unwrap_err();

    assert_eq!(after_commit.exit_code(), 3);
    let text = after_commit.to_string();
    assert!(text.starts_with("DEMO-KB-001 gate.checks\n"), "got {text}");
    assert!(text.contains("\nchecked "), "got {text}");
    assert_eq!(after_verify.exit_code(), 3);
    let text = after_verify.to_string();
    assert!(text.starts_with("DEMO-KB-001 gate.review\n"), "got {text}");
    assert!(list_review_moves(&test_tools).is_empty());
}

/// Uncommitted files are not in the tree the gate compares, so a card
/// must not move with them.
#[test]
fn promote_card_refuses_dirty_worktree() {
    let mut test_tools = make_gate_tools();
    let (worktree, factory) = pass_gate(&mut test_tools);
    fs::write(worktree.join("scratch.txt"), "not saved\n").unwrap();

    let refusal = read_refusal(run_promote(&test_tools, &factory, None));

    assert_eq!(
        refusal,
        "DEMO-KB-001 gate.clean\nworktree has unsaved changes\ncommit, then run it again"
    );
    assert!(list_review_moves(&test_tools).is_empty());
}

/// `card move` would move a card back from any stage, so promote and
/// even an override must leave a card that is not active where it is.
#[test]
fn promote_card_refuses_card_not_active() {
    let mut test_tools = make_gate_tools();
    let factory = write_profile(&test_tools, &["true"], "30s");
    let note = test_tools.cards.card_notes.get_mut(KEY).unwrap();
    note.stage = Some(Stage::InReview);

    let plain = read_refusal(run_promote(&test_tools, &factory, None));
    let overridden = read_refusal(run_promote(&test_tools, &factory, Some("urgent fix")));

    let expected =
        "DEMO-KB-001 promote refused\nnot active (in-review)\nonly an active card is promoted";
    assert_eq!(plain, expected);
    assert_eq!(overridden, expected);
    assert!(list_review_moves(&test_tools).is_empty());
    assert_eq!(read_record(&test_tools, KEY), None);
}

/// An answer the worker has not acted on yet must hold the card back,
/// or review sees work built before the user's decision. Only the
/// worker's report in a later minute shows the answer was used.
#[test]
fn promote_card_waits_for_report_after_answer() {
    let mut test_tools = make_gate_tools();
    let note = test_tools.cards.card_notes.get_mut(KEY).unwrap();
    note.open_questions = vec![make_item(1, "Keep the old flag?", &[])];
    let (_, factory) = pass_gate(&mut test_tools);
    let key = KEY.parse().unwrap();
    let answered = make_time("2026-11-11T22:45:30+00:00[UTC]");
    run_answer(&test_tools.tools(), &key, 1, "A", &answered).unwrap();
    log_plain_report(&test_tools, "demo-kb-001-review-1", 47);
    log_plain_report(&test_tools, "demo-kb-001-fix", 45);

    let same_minute = read_refusal(run_promote(&test_tools, &factory, None));
    log_plain_report(&test_tools, "demo-kb-001-fix", 46);
    let lines = run_promote(&test_tools, &factory, None).unwrap();

    assert_eq!(
        same_minute,
        "DEMO-KB-001 gate.answer\nanswer not yet used\nthe worker reports, then promote"
    );
    assert_eq!(lines, ["DEMO-KB-001 moved to in-review"]);
}

/// The user's override skips every rule, so the card must say why it
/// passed, and the record and event must show it was an override.
#[test]
fn promote_card_override_records_reason() {
    let test_tools = make_gate_tools();
    let factory = write_profile(&test_tools, &["true"], "30s");

    let lines = run_promote(&test_tools, &factory, Some("urgent fix")).unwrap();

    assert_eq!(lines, ["DEMO-KB-001 moved to in-review (override)"]);
    assert_eq!(list_review_moves(&test_tools), [KEY]);
    assert_eq!(
        *test_tools.cards.notes.borrow(),
        [(
            KEY.to_owned(),
            "gate passed by the user: urgent fix".to_owned()
        )]
    );
    let record = read_record(&test_tools, KEY).unwrap();
    assert_eq!(record["override_note"]["reason"], "urgent fix");
    let events = read_events(&test_tools.run_path());
    let promoted = events
        .iter()
        .find(|event| event["event"] == "card_promoted");
    assert_eq!(promoted.unwrap()["overridden"], true);
}

/// A project with no check profile has no gate, so promote moves the
/// card as `card move` would, and the card says no gate ran.
#[test]
fn promote_card_without_profile_moves_with_note() {
    let test_tools = make_gate_tools();
    let missing = test_tools.path().join("no-hub-factory.toml");

    let lines = run_promote(&test_tools, &missing, None).unwrap();

    assert_eq!(lines, ["DEMO-KB-001 moved to in-review (no gate)"]);
    assert_eq!(list_review_moves(&test_tools), [KEY]);
    assert_eq!(
        *test_tools.cards.notes.borrow(),
        [(KEY.to_owned(), "no gate for this project".to_owned())]
    );
}

/// A card that comes back from review starts a new fix loop. Left at
/// the limit, its first change request would stall it at once.
#[test]
fn promote_card_resets_correction_rounds() {
    let mut test_tools = make_gate_tools();
    let (_, factory) = pass_gate(&mut test_tools);
    let mut record = read_record(&test_tools, KEY).unwrap();

    // A passed gate whose card is at the limit.
    record["correction_rounds"] = json!(2);
    record["previous_review"] = record["review"].clone();
    write_record(&test_tools, KEY, &record);
    run_promote(&test_tools, &factory, None).unwrap();
    let passed = read_record(&test_tools, KEY).unwrap();

    // A change request at the limit, which only the override passes.
    record["review"]["verdict"] = json!("changes_requested");
    record["previous_review"] = record["review"].clone();
    write_record(&test_tools, KEY, &record);
    run_promote(&test_tools, &factory, Some("urgent fix")).unwrap();
    let overridden = read_record(&test_tools, KEY).unwrap();

    for record in [passed, overridden] {
        assert_eq!(record["correction_rounds"], 0);
        assert_eq!(record["previous_review"], Value::Null);
    }
}

/// Anyone may run `hub gate check` at any time, so it must change no
/// file and no event, and must show `fail` where promote would refuse.
#[test]
fn print_gate_rules_flags_commit_without_writes() {
    let mut test_tools = make_gate_tools();
    let (worktree, factory) = pass_gate(&mut test_tools);
    commit_file(&worktree, "later.txt");
    let gates = test_tools.state_folder().join("hub/gates");
    let list_files = || {
        let mut names: Vec<String> = fs::read_dir(&gates)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let files_before = list_files();
    let record_before = read_record(&test_tools, KEY);
    let events_before = read_events(&test_tools.run_path()).len();

    let key = KEY.parse().unwrap();
    let lines = print_gate_rules(&test_tools.tools(), &test_tools.run(), &key, &factory)
        .unwrap()
        .lines;

    assert_eq!(lines[0], "DEMO-KB-001 gate");
    assert!(lines.contains(&"ok   gate.clean".to_owned()), "{lines:?}");
    assert!(
        lines.contains(&"fail gate.checks   other tree".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"fail gate.review   other tree".to_owned()),
        "{lines:?}"
    );
    assert!(lines.len() <= 16, "{lines:?}");
    assert_eq!(list_files(), files_before);
    assert_eq!(read_record(&test_tools, KEY), record_before);
    assert_eq!(read_events(&test_tools.run_path()).len(), events_before);
}

/// The user's reset clears the correction limit without moving the
/// card, so it must clear both halves of the limit and keep the rest of
/// the record. `hub gate check` names the limit as `gate.rounds`, so
/// the user sees why the card stalled.
#[test]
fn reset_rounds_clears_correction_limit() {
    let test_tools = make_gate_tools();
    let factory = write_profile(&test_tools, &["true"], "30s");
    let review = json!({
        "session": "demo-kb-001-review-2",
        "verdict": "changes_requested",
        "commit": "a".repeat(40),
        "tree_hash": "b".repeat(40),
        "p0": 0,
        "p1": 1,
        "at": "2026-11-11T22:30:00Z",
    });
    let record = json!({
        "workers": ["demo-kb-001-fix"],
        "review": review,
        "previous_review": review,
        "correction_rounds": 2,
    });
    write_record(&test_tools, KEY, &record);

    let key = KEY.parse().unwrap();
    let check_rules = || {
        print_gate_rules(&test_tools.tools(), &test_tools.run(), &key, &factory)
            .unwrap()
            .lines
    };
    let rules_before = check_rules();
    let lines = reset_rounds(&test_tools.tools(), &key).unwrap().lines;
    let rules_after = check_rules();

    let at_limit = "fail gate.rounds   limit reached".to_owned();
    let cleared = "ok   gate.rounds".to_owned();
    assert!(rules_before.contains(&at_limit), "{rules_before:?}");
    assert!(rules_after.contains(&cleared), "{rules_after:?}");
    assert_eq!(lines, ["DEMO-KB-001 rounds reset to 0"]);
    let record = read_record(&test_tools, KEY).unwrap();
    assert_eq!(record["correction_rounds"], 0);
    assert_eq!(record["previous_review"], Value::Null);
    assert_eq!(record["workers"], json!(["demo-kb-001-fix"]));
    assert_eq!(record["review"]["verdict"], "changes_requested");
}
