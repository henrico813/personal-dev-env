//! Tests of `hub report`.

use std::fs;
use std::io;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use hub::external::herdr::{Agent, AgentStatus};
use hub::messages::reports::{ReportRequest, run_report};
use hub::shared::HubError;
use serde_json::json;

use crate::commands::{make_invocation, name_watched_hub, run_hub, wait_for_script_calls};
use crate::common::{
    TempFolder, TestTools, make_agent, make_card_repo, make_opencode_session, make_time_1830,
    read_events, run_git,
};

/// A worker's report restarts a dead watch, since the hub learns of a
/// report only from the watch. A report written whose event failed
/// still restarts it.
#[test]
fn report_restarts_dead_watch_once_written() {
    for is_log_writable in [true, false] {
        let mut test_tools = TestTools::new();
        test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Working)];
        test_tools.own_pane = Some("w1:docs-fix".to_owned());
        name_watched_hub(&test_tools);
        let run = test_tools.run_path();
        let log = run.join("events.jsonl");
        if !is_log_writable {
            // A read-only log fails the event after the report is written.
            // Root can still write it, so this case fails for root.
            fs::set_permissions(&log, fs::Permissions::from_mode(0o444)).unwrap();
        }
        let report = test_tools.path().join("report.md");
        fs::write(&report, "PR opened.\n").unwrap();
        let program = test_tools.write_script("hub", "", "", 0);
        let mut invocation = make_invocation(&test_tools);
        invocation.this_program = Ok(program.clone());
        let args = [
            "report",
            report.to_str().unwrap(),
            "--run",
            run.to_str().unwrap(),
        ];

        let reported = run_hub(&invocation, &args);

        if is_log_writable {
            let lines = reported.unwrap();
            assert!(
                lines.contains(&"hub watch restarted".to_owned()),
                "{lines:?}"
            );
        } else {
            let is_partly_done = matches!(reported, Err(HubError::PartlyDone { .. }));
            assert!(is_partly_done, "{reported:?}");
        }
        assert_eq!(wait_for_script_calls(&program), [["watch", "run"]]);
    }
}

/// A worker whose folder is gone, such as a removed worktree, must
/// still report. A report that stops there never reaches the hub.
#[test]
fn report_goes_out_from_removed_folder() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Working)];
    test_tools.own_pane = Some("w1:docs-fix".to_owned());
    let run = test_tools.run_path();
    let report = test_tools.path().join("report.md");
    fs::write(&report, "PR opened.\n").unwrap();
    let mut invocation = make_invocation(&test_tools);
    invocation.current_folder = Err(io::Error::from(io::ErrorKind::NotFound));
    let args = [
        "report",
        report.to_str().unwrap(),
        "--run",
        run.to_str().unwrap(),
    ];

    let reported = run_hub(&invocation, &args);

    assert!(reported.is_ok(), "{reported:?}");
    assert!(run.join("report-docs-fix.md").exists());
}

/// Runs `hub report` with these arguments and `input` on standard
/// input, with `HUB_RUN` set to `run`, in the pane `w4:p2` of the
/// stand-in Herdr in `folder`.
fn run_hub_report(folder: &Path, run: &Path, args: &[&str], input: &str) -> Output {
    // The child gets only these variables, so the user's own run folder
    // and Herdr are never reached.
    let mut child = Command::new(env!("CARGO_BIN_EXE_hub"))
        .arg("report")
        .args(args)
        .current_dir(folder)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", folder.display()))
        .env("HOME", folder)
        .env("HERDR_SOCKET_PATH", folder.join("herdr.sock"))
        .env("HERDR_PANE_ID", "w4:p2")
        .env("HUB_RUN", run)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// Workers send a report as `hub report FILE` or pipe it into
/// `hub report -`, and Herdr names the report after the pane's agent.
/// When either way stops reaching the run folder, the worker's report
/// never reaches its hub.
#[test]
fn hub_report_reads_file_and_stdin() {
    let folder = TempFolder::new();
    let agent = r#"{"result":{"agent":{"name":"docs-fix","agent":"opencode",
        "agent_status":"working","pane_id":"w4:p2","workspace_id":"w4","tab_id":"w4:t2",
        "focused":false,"state_change_seq":1288}}}"#;
    folder.write_script("herdr", agent, "", 0);
    let run = folder.path().join("run");
    fs::create_dir(&run).unwrap();
    let file = folder.path().join("report.md");
    fs::write(&file, "From a file.\n").unwrap();
    let report = run.join("report-docs-fix.md");

    let from_file = run_hub_report(folder.path(), &run, &[file.to_str().unwrap()], "");

    assert!(
        from_file.status.success(),
        "{}",
        String::from_utf8_lossy(&from_file.stderr)
    );
    assert_eq!(fs::read_to_string(&report).unwrap(), "From a file.\n");

    let from_stdin = run_hub_report(folder.path(), &run, &["-"], "From standard input.\n");

    assert!(
        from_stdin.status.success(),
        "{}",
        String::from_utf8_lossy(&from_stdin.stderr)
    );
    assert_eq!(
        fs::read_to_string(&report).unwrap(),
        "From standard input.\n"
    );
}

/// Running workers still have handoffs that run `hub report NAME` or
/// `hub report NAME FILE`. Each old form must fail as wrong usage, so
/// the worker can tell its command is out of date. A missing FILE that
/// is a path still gets the plain file error, since a worker that
/// mistyped a path would be misled by a hint about names.
#[test]
fn hub_report_explains_each_wrong_argument() {
    let folder = TempFolder::new();
    let run = folder.path().join("run");
    fs::create_dir(&run).unwrap();
    let file = folder.path().join("report.md");
    fs::write(&file, "PR opened.\n").unwrap();
    let missing = folder.path().join("missing.md");
    let cases = [
        ("old-name", vec!["docs-fix"], 2, "hub report takes no name"),
        (
            "old-name-and-file",
            vec!["docs-fix", file.to_str().unwrap()],
            2,
            "unexpected argument",
        ),
        (
            "missing-path",
            vec![missing.to_str().unwrap()],
            1,
            "No such file",
        ),
    ];
    for (case_name, args, expected_code, expected_error) in cases {
        let output = run_hub_report(folder.path(), &run, &args, "PR opened.\n");

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(expected_code),
            "{case_name}: {stderr}"
        );
        assert!(stderr.contains(expected_error), "{case_name}: {stderr}");
    }
}

/// A `hub report` request for this text, run in `folder`, with its
/// header checked.
fn make_report_request(text: &str, folder: &Path) -> ReportRequest {
    ReportRequest {
        text: text.to_owned(),
        raw: false,
        folder: folder.to_owned(),
    }
}

/// Test tools whose own pane holds the worker `docs-fix`.
fn make_worker_tools() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("docs-fix", AgentStatus::Working));
    test_tools.own_pane = Some("w1:docs-fix".to_owned());
    test_tools
}

/// Test tools whose own pane holds NAME, a session of DEMO-1, and whose
/// DEMO-1 gate record lists only the worker `demo-1-impl`.
fn make_gate_session_tools(name: &str) -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent(name, AgentStatus::Working));
    test_tools.own_pane = Some(format!("w1:{name}"));
    let gates = test_tools.state_folder().join("hub/gates");
    fs::create_dir_all(&gates).unwrap();
    fs::write(gates.join("DEMO-1.json"), r#"{"workers": ["demo-1-impl"]}"#).unwrap();
    test_tools
}

/// Sends TEXT as a report from the tools' own session, and returns the
/// workers of the DEMO-1 gate record after it.
fn report_and_read_gate_workers(test_tools: &TestTools, text: &str) -> serde_json::Value {
    run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &make_report_request(text, &test_tools.run_path()),
        &make_time_1830(),
    )
    .unwrap();
    let record = test_tools.state_folder().join("hub/gates/DEMO-1.json");
    let record: serde_json::Value = serde_json::from_slice(&fs::read(record).unwrap()).unwrap();
    record["workers"].clone()
}

/// Returns the one line git prints for `args` in `folder`.
fn read_git_line(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Workers write reports with `hub report` instead of their file
/// tools. A report that keeps part of the old one misleads the hub,
/// and a wrong line count hides a cut-off report.
#[test]
fn run_report_replaces_report_and_counts_lines() {
    let test_tools = make_worker_tools();
    let report = test_tools.run_path().join("report-docs-fix.md");
    fs::write(&report, "Old report.\n").unwrap();
    let request = make_report_request("PR opened.\nChecks pass.\n", &test_tools.run_path());

    let outcome = run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time_1830(),
    )
    .unwrap();

    assert_eq!(outcome.lines, ["report docs-fix written, 2 lines"]);
    assert_eq!(
        fs::read_to_string(&report).unwrap(),
        "PR opened.\nChecks pass.\n"
    );
}

/// A worker that typed another name wrote a report its hub never
/// read, and the watch prodded it for days. The report takes the name
/// of the session that runs `hub report`, found by its OpenCode
/// session even when `HERDR_PANE_ID` names another pane.
#[test]
fn run_report_writes_under_own_agent_name() {
    let mut test_tools = TestTools::new();
    for (name, session) in [("docs-fix", "ses_docs"), ("other-worker", "ses_other")] {
        test_tools.herdr.agents.push(Agent {
            session_id: Some(session.to_owned()),
            ..make_agent(name, AgentStatus::Working)
        });
    }
    test_tools.own_pane = Some("w1:other-worker".to_owned());
    test_tools.own_session = Some(make_opencode_session("ses_docs"));

    let request = make_report_request("PR opened.\n", &test_tools.run_path());

    run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time_1830(),
    )
    .unwrap();

    let run_path = test_tools.run_path();
    let report = fs::read_to_string(run_path.join("report-docs-fix.md")).unwrap();
    assert_eq!(report, "PR opened.\n");
    assert!(!run_path.join("report-other-worker.md").exists());
}

/// A worker that pipes nothing into `hub report` must not blank the
/// report it already wrote.
#[test]
fn run_report_empty_text_writes_nothing() {
    let test_tools = TestTools::new();
    let report = test_tools.run_path().join("report-docs-fix.md");
    fs::write(&report, "PR opened.\n").unwrap();

    let request = make_report_request(" \n", &test_tools.run_path());

    let error = run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time_1830(),
    )
    .unwrap_err();

    assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
    assert_eq!(fs::read_to_string(&report).unwrap(), "PR opened.\n");
}

/// The event is the record of a worker's result that code can check.
/// Each status word, the summary, the checks and a reviewer's verdict
/// must reach it as the header gave them.
#[test]
fn run_report_records_header_fields() {
    for status in ["checkpoint", "completed", "needs_input", "blocked"] {
        let test_tools = make_worker_tools();
        let text = format!(
            "---\n\
             status: {status}\n\
             summary: \"Fixed the typo\"\n\
             checks: [{{ cmd: \"cargo test\", exit: 0 }}]\n\
             review: {{ verdict: changes_requested, commit: \"1a2b3c4\", p0: 1, p1: 2 }}\n\
             ---\n\
             PR opened.\n"
        );

        run_report(
            &test_tools.tools(),
            &test_tools.run(),
            &make_report_request(&text, &test_tools.run_path()),
            &make_time_1830(),
        )
        .unwrap();

        let events = read_events(&test_tools.run_path());
        assert_eq!(events.len(), 1, "{status}");
        let event = &events[0];
        assert_eq!(event["status"], status);
        assert_eq!(event["summary"], "Fixed the typo", "{status}");
        assert_eq!(
            event["checks"],
            json!([{ "cmd": "cargo test", "exit": 0 }]),
            "{status}"
        );
        assert_eq!(
            event["review"],
            json!({ "verdict": "changes_requested", "commit": "1a2b3c4", "p0": 1, "p1": 2 }),
            "{status}"
        );
    }
}

/// A sample report file the user can open must produce exactly the
/// event its sample file holds, so a header field lost on the way
/// fails here. The sample keeps `follow_up_notes` out of the event,
/// since they are checked and not recorded.
#[test]
fn run_report_matches_sample_event() {
    let test_tools = make_worker_tools();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples");
    let text = fs::read_to_string(samples.join("report-with-header.md")).unwrap();
    let expected: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(samples.join("report-with-header.event.json")).unwrap(),
    )
    .unwrap();

    // The run folder is outside any worktree, so `files` is empty,
    // `tree_hash` is absent and `dirty` is false. The fixed time
    // makes `at` the same on every run.
    run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &make_report_request(&text, &test_tools.run_path()),
        &make_time_1830(),
    )
    .unwrap();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0], expected);
}

/// The hub trusts the event to say what a worker changed, so the files
/// and tree hash must be git's, never the header's. A rename is listed
/// under both names.
#[test]
fn run_report_records_files_and_tree_hash() {
    let test_tools = make_worker_tools();
    let repo = test_tools.path().join("repo");
    let main = make_card_repo(&repo);
    // The branch point holds two files. The worktree deletes one and
    // renames the other.
    fs::write(main.join("deleted.txt"), "zero\n").unwrap();
    fs::write(main.join("old-name.txt"), "four\n").unwrap();
    run_git(&main, &["add", "deleted.txt", "old-name.txt"]);
    run_git(&main, &["commit", "-m", "add files to delete and rename"]);
    run_git(&main, &["push", "origin", "HEAD"]);
    // The remote's `HEAD` names the default branch, whatever git calls
    // a new branch on this machine.
    run_git(&main, &["remote", "set-head", "origin", "--auto"]);
    let worktree = repo.join("card-wt");
    run_git(&worktree, &["merge", "--ff-only", "origin/HEAD"]);
    // The default branch moves on after the branch point, as it does
    // while a worker builds. Its new file is not the worker's change.
    fs::write(main.join("later.txt"), "three\n").unwrap();
    run_git(&main, &["add", "later.txt"]);
    run_git(&main, &["commit", "-m", "move the default branch on"]);
    run_git(&main, &["push", "origin", "HEAD"]);
    // The local default branch is reset to the first commit, as in a
    // main checkout nobody pulled. Only the remote's `HEAD` is current.
    run_git(&main, &["reset", "--hard", "HEAD~2"]);
    // The worker deletes one file, renames one, commits one and leaves
    // one untracked.
    run_git(&worktree, &["rm", "deleted.txt"]);
    run_git(&worktree, &["mv", "old-name.txt", "new-name.txt"]);
    fs::write(worktree.join("committed.txt"), "one\n").unwrap();
    run_git(&worktree, &["add", "committed.txt"]);
    run_git(&worktree, &["commit", "-m", "add, delete and rename files"]);
    fs::write(worktree.join("untracked.txt"), "two\n").unwrap();
    let text = "---\n\
                status: checkpoint\n\
                files: [{ path: made-up.txt, change: M }]\n\
                tree_hash: made-up\n\
                ---\n\
                PR opened.\n";

    run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &make_report_request(text, &worktree),
        &make_time_1830(),
    )
    .unwrap();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert_eq!(event["event"], "report_recorded");
    assert_eq!(event["name"], "docs-fix");
    assert_eq!(
        event["files"],
        json!([
            { "path": "committed.txt", "change": "A" },
            { "path": "deleted.txt", "change": "D" },
            { "path": "new-name.txt", "change": "A" },
            { "path": "old-name.txt", "change": "D" },
            { "path": "untracked.txt", "change": "A" },
        ])
    );
    assert_eq!(
        event["tree_hash"],
        read_git_line(&worktree, &["rev-parse", "HEAD^{tree}"])
    );
    assert_eq!(event["dirty"], true);
}

/// A worker often reports before it commits. An unstaged edit to a
/// tracked file must still be listed, or the hub misses it.
#[test]
fn run_report_lists_uncommitted_tracked_edit() {
    let test_tools = make_worker_tools();
    let repo = test_tools.path().join("repo");
    let main = make_card_repo(&repo);
    fs::write(main.join("edited.txt"), "one\n").unwrap();
    run_git(&main, &["add", "edited.txt"]);
    run_git(&main, &["commit", "-m", "add a file to edit"]);
    run_git(&main, &["push", "origin", "HEAD"]);
    run_git(&main, &["remote", "set-head", "origin", "--auto"]);
    let worktree = repo.join("card-wt");
    run_git(&worktree, &["merge", "--ff-only", "origin/HEAD"]);
    fs::write(worktree.join("edited.txt"), "two\n").unwrap();

    run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &make_report_request("PR opened.\n", &worktree),
        &make_time_1830(),
    )
    .unwrap();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0]["files"],
        json!([{ "path": "edited.txt", "change": "M" }])
    );
}

/// A report is a worker's only way to reach the hub, so a git failure
/// must not refuse it. Its event then holds nothing about the worktree.
#[test]
fn run_report_saves_report_when_git_fails() {
    let test_tools = make_worker_tools();
    // git cannot read a folder whose `.git` is a file with other text.
    let folder = test_tools.path().join("broken");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(".git"), "not a git file\n").unwrap();

    let outcome = run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &make_report_request("PR opened.\n", &folder),
        &make_time_1830(),
    )
    .unwrap();

    let run_path = test_tools.run_path();
    let report = fs::read_to_string(run_path.join("report-docs-fix.md")).unwrap();
    assert_eq!(report, "PR opened.\n");
    assert_eq!(outcome.lines.len(), 2, "{:?}", outcome.lines);
    let has_git_line = outcome.lines[1].starts_with("worktree not recorded: ");
    assert!(has_git_line, "{:?}", outcome.lines);
    let events = read_events(&run_path);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["files"], json!([]));
    assert!(events[0].get("tree_hash").is_none(), "{}", events[0]);
}

/// A worker whose header fails a check must learn it at once, with the
/// field to fix. A refused report that still replaced the older one, or
/// left an event, would tell the hub of work that was never reported.
#[test]
fn run_report_refuses_bad_header_naming_field() {
    let failed_check = "---\nstatus: completed\nchecks: [{ cmd: \"cargo test\", exit: 1 }]\n---\n";
    let note_without_file = "---\nstatus: checkpoint\nfollow_up_notes: [{ note: unused }]\n---\n";
    let cases = [
        ("no-status", "---\nsummary: PR opened\n---\n", "status"),
        (
            "two-line-summary",
            "---\nstatus: checkpoint\nsummary: |\n  one\n  two\n---\n",
            "summary",
        ),
        ("note-without-file", note_without_file, "follow_up_notes"),
        (
            "unknown-status",
            "---\nstatus: done\n---\nPR opened.\n",
            "status",
        ),
        ("completed-with-failed-check", failed_check, "checks"),
        (
            "completed-with-no-checks",
            "---\nstatus: completed\n---\n",
            "checks",
        ),
        ("no-closing-line", "---\nstatus: checkpoint\n", "---"),
        ("unclosed-list", "---\nstatus: [checkpoint\n---\n", "yaml"),
        ("not-a-map", "---\njust text\n---\n", "yaml"),
    ];
    for (case, text, field) in cases {
        let test_tools = make_worker_tools();
        let report = test_tools.run_path().join("report-docs-fix.md");
        fs::write(&report, "Old report.\n").unwrap();

        let error = run_report(
            &test_tools.tools(),
            &test_tools.run(),
            &make_report_request(text, &test_tools.run_path()),
            &make_time_1830(),
        )
        .unwrap_err();

        assert_eq!(error.exit_code(), 3, "{case}");
        let expected_start = format!("report header: {field}: ");
        let message = error.to_string();
        assert!(message.starts_with(&expected_start), "{case}: {error}");
        assert_eq!(message.lines().count(), 1, "{case}: {error}");
        assert_eq!(
            fs::read_to_string(&report).unwrap(),
            "Old report.\n",
            "{case}"
        );
        assert!(read_events(&test_tools.run_path()).is_empty(), "{case}");
    }
}

/// A plain report may start with a `---` line, such as a note with
/// front matter, and `raw` is the only way to send it. The text must
/// be saved whole, with no status taken from it.
#[test]
fn run_report_raw_skips_header_checks() {
    let test_tools = make_worker_tools();
    let text = "---\nstatus: done\n---\nPR opened.\n";
    let request = ReportRequest {
        raw: true,
        ..make_report_request(text, &test_tools.run_path())
    };

    run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time_1830(),
    )
    .unwrap();

    let run_path = test_tools.run_path();
    let report = fs::read_to_string(run_path.join("report-docs-fix.md")).unwrap();
    assert_eq!(report, text);
    let events = read_events(&run_path);
    assert_eq!(events.len(), 1);
    assert!(events[0].get("status").is_none(), "{}", events[0]);
}

/// A report with no header must be saved whole and get no status,
/// even when a `---` line comes later in it.
#[test]
fn run_report_saves_report_without_header() {
    let test_tools = make_worker_tools();
    let text = "PR opened.\n---\nstatus: done\n---\n";

    run_report(
        &test_tools.tools(),
        &test_tools.run(),
        &make_report_request(text, &test_tools.run_path()),
        &make_time_1830(),
    )
    .unwrap();

    let run_path = test_tools.run_path();
    let report = fs::read_to_string(run_path.join("report-docs-fix.md")).unwrap();
    assert_eq!(report, text);
    let events = read_events(&run_path);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "report_recorded");
    assert_eq!(events[0]["name"], "docs-fix");
    assert!(events[0].get("status").is_none(), "{}", events[0]);
}

/// A fourth follow-up note is refused, not cut, so the worker picks
/// which three matter.
#[test]
fn run_report_refuses_fourth_follow_up_note() {
    let test_tools = make_worker_tools();
    let run_path = test_tools.run_path();
    let note = "{ note: \"The old flag is unused\", file: src/cli.rs }";
    let make_text = |count: usize| {
        let notes = vec![note; count].join(", ");
        format!("---\nstatus: checkpoint\nfollow_up_notes: [{notes}]\n---\nHalf done.\n")
    };
    let three_notes = make_report_request(&make_text(3), &run_path);
    let four_notes = make_report_request(&make_text(4), &run_path);
    let now = make_time_1830();

    run_report(&test_tools.tools(), &test_tools.run(), &three_notes, &now).unwrap();
    let error = run_report(&test_tools.tools(), &test_tools.run(), &four_notes, &now).unwrap_err();

    assert_eq!(
        error.to_string(),
        "report header: follow_up_notes: 4 notes, at most 3"
    );
    let report = fs::read_to_string(run_path.join("report-docs-fix.md")).unwrap();
    assert_eq!(report, make_text(3));
    assert_eq!(read_events(&run_path).len(), 1);
}

/// A session of the card that reports with no review block joins the
/// card's workers, such as one that took over by handoff, once for all
/// its reports. Left out, it could later approve the code it wrote.
#[test]
fn run_report_adds_worker_to_gate_record() {
    let test_tools = make_gate_session_tools("demo-1-fix");

    report_and_read_gate_workers(&test_tools, "PR opened.\n");
    let workers = report_and_read_gate_workers(&test_tools, "CI passed.\n");

    assert_eq!(workers, json!(["demo-1-impl", "demo-1-fix"]));
}

/// A report that holds a review block leaves the workers alone, even
/// from a session not named as a card review. Added as a worker, the
/// reviewer would have its own review refused, and no card could pass
/// the gate.
#[test]
fn run_report_keeps_reviewer_out_of_record() {
    let test_tools = make_gate_session_tools("demo-1-check");
    let text = "---\n\
                status: checkpoint\n\
                review: { verdict: approved, commit: \"1a2b3c4\", p0: 0, p1: 0 }\n\
                ---\n\
                Approved.\n";

    let workers = report_and_read_gate_workers(&test_tools, text);

    assert_eq!(workers, json!(["demo-1-impl"]));
}

/// A card review session that asks the hub a question sends a report
/// with no review block. Added as a worker then, it would have its
/// review refused once it sends one.
#[test]
fn run_report_never_adds_review_session() {
    let test_tools = make_gate_session_tools("demo-1-review-1");

    let workers = report_and_read_gate_workers(&test_tools, "Which commit do I review?\n");

    assert_eq!(workers, json!(["demo-1-impl"]));
}
