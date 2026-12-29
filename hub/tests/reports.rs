mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use hub::commands::reports::{
    CardChoice, ReadRequest, ReportRequest, run_note, run_read, run_report,
};
use hub::external::herdr::{Agent, AgentStatus};
use hub::shared::HubError;
use serde_json::json;

use common::{
    TestTools, make_agent, make_card_repo, make_opencode_session, make_time, make_time_1830,
    read_events, run_git,
};

/// A `hub read` request for `name` with this note and card.
fn make_read_request(name: &str, note: Option<&str>, card: CardChoice) -> ReadRequest {
    ReadRequest {
        name: name.parse().unwrap(),
        note: note.map(str::to_owned),
        card,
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

/// The hub acts on what `hub read` prints. A report left unarchived
/// wakes `hub next` again, a note stamped with another time no longer
/// matches its archive, and a missing `read` event leaves the hub
/// unsure whether it answered the report. The `unread` line lets the
/// hub read the next report in the same step, and lists no archive.
#[test]
fn run_read_archives_logs_and_lists_unread() {
    let test_tools = TestTools::new();
    let run_path = test_tools.run_path();
    fs::write(run_path.join("report-docs-fix.md"), "PR opened.\n").unwrap();
    fs::write(run_path.join("report-notes-fix.md"), "Rebased.\n").unwrap();
    fs::write(run_path.join("report-old.1200.read"), "Handled.\n").unwrap();
    fs::write(
        run_path.join("notes.md"),
        "## 2026-11-11\n- 1200 earlier line\n",
    )
    .unwrap();
    let request = make_read_request("docs-fix", Some("docs-fix opened #9."), CardChoice::NoCard);
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let outcome = run_read(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap();

    assert_eq!(outcome.lines, ["PR opened.", "unread: notes-fix"]);
    assert!(!run_path.join("report-docs-fix.md").exists());
    assert_eq!(
        fs::read_to_string(run_path.join("report-docs-fix.2214.read")).unwrap(),
        "PR opened.\n"
    );
    assert_eq!(
        fs::read_to_string(run_path.join("notes.md")).unwrap(),
        "## 2026-11-11\n- 1200 earlier line\n- 2214 docs-fix opened #9.\n"
    );
    let events = read_events(&run_path);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "read");
    assert_eq!(events[0]["name"], "docs-fix");
    assert_eq!(events[0]["archive"], "report-docs-fix.2214.read");
}

/// A session can write a new report within a minute of the last, such
/// as a question right after a plan. Reusing the first archive name
/// would replace the first report, and the hub would lose it.
#[test]
fn run_read_keeps_reports_from_same_minute() {
    let test_tools = TestTools::new();
    let run_path = test_tools.run_path();
    let request = make_read_request("docs-fix", None, CardChoice::NoCard);
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    fs::write(run_path.join("report-docs-fix.md"), "Plan ready.\n").unwrap();
    run_read(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap();
    fs::write(run_path.join("report-docs-fix.md"), "Question.\n").unwrap();

    run_read(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap();

    assert_eq!(
        fs::read_to_string(run_path.join("report-docs-fix.2214.read")).unwrap(),
        "Plan ready.\n"
    );
    assert_eq!(
        fs::read_to_string(run_path.join("report-docs-fix.2214-2.read")).unwrap(),
        "Question.\n"
    );
}

/// A mistyped name must not log a note, a `read` event or a card's
/// Log line for a report the hub never read. Exit 3 tells the hub the
/// read did not happen.
#[test]
fn run_read_missing_report_writes_no_note() {
    let test_tools = TestTools::new();
    let request = make_read_request(
        "docs-fx",
        Some("Done."),
        CardChoice::Given("demo-kb-012".parse().unwrap()),
    );
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let error = run_read(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap_err();

    assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
    assert!(!test_tools.run_path().join("notes.md").exists());
    assert!(read_events(&test_tools.run_path()).is_empty());
    assert!(test_tools.cards.notes.borrow().is_empty());
}

/// `card note` can fail after the report moved to its archive, such as
/// when the vault cannot be reached. A second `hub read` then finds
/// nothing unread, so the error must name the archive or the hub loses
/// the report.
#[test]
fn run_read_names_archive_when_card_fails() {
    let mut test_tools = TestTools::new();
    test_tools.cards.note_error = Some("card: vault not found".to_owned());
    let run_path = test_tools.run_path();
    fs::write(run_path.join("report-docs-fix.md"), "Merged.\n").unwrap();
    let request = make_read_request(
        "docs-fix",
        Some("merged #9"),
        CardChoice::Given("demo-kb-012".parse().unwrap()),
    );
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let error = run_read(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap_err();

    assert_eq!(error.exit_code(), 1);
    let HubError::PartlyDone { done, error: cause } = error else {
        panic!("expected PartlyDone, got {error:?}");
    };
    assert_eq!(done, "archived report-docs-fix.2214.read");
    assert!(matches!(*cause, HubError::Card(_)), "{cause:?}");
    assert_eq!(
        fs::read_to_string(run_path.join("report-docs-fix.2214.read")).unwrap(),
        "Merged.\n"
    );
}

/// `--card` puts the hub's note on the card's Log, where the user and
/// later sessions read the card's history. A note on the wrong card
/// tells another card's story.
#[test]
fn run_read_card_notes_the_right_card() {
    let cases = [
        (
            "key-in-name",
            "demo-kb-007-impl",
            CardChoice::FromName,
            "DEMO-KB-007",
        ),
        (
            "key-given",
            "docs-fix",
            CardChoice::Given("demo-kb-012".parse().unwrap()),
            "DEMO-KB-012",
        ),
    ];

    for (case_name, name, card, expected_key) in cases {
        let test_tools = TestTools::new();
        fs::write(
            test_tools.run_path().join(format!("report-{name}.md")),
            "Merged.\n",
        )
        .unwrap();
        let request = make_read_request(name, Some("merged #9"), card);
        let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

        run_read(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap();

        assert_eq!(
            *test_tools.cards.notes.borrow(),
            [(expected_key.to_owned(), "merged #9".to_owned())],
            "{case_name}"
        );
    }
}

/// `--card` with no key is a usage mistake when the session's name
/// has no key either. The hub must catch it before the report moves.
/// Archiving first would hide the report from the next `hub read`.
#[test]
fn run_read_card_without_key_changes_nothing() {
    let test_tools = TestTools::new();
    fs::write(
        test_tools.run_path().join("report-docs-fix.md"),
        "Merged.\n",
    )
    .unwrap();
    let request = make_read_request("docs-fix", Some("merged #9"), CardChoice::FromName);
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let error = run_read(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap_err();

    assert!(matches!(error, HubError::Usage(_)), "{error:?}");
    assert!(test_tools.run_path().join("report-docs-fix.md").exists());
    assert!(!test_tools.run_path().join("notes.md").exists());
}

/// Hubs typed note times by hand, up to two and a half hours off, and
/// a log over several days had no dates. The note takes the real local
/// time, and a date heading starts each new day once.
#[test]
fn run_note_stamps_time_and_day_heading() {
    let test_tools = TestTools::new();
    let notes = test_tools.run_path().join("notes.md");
    fs::write(&notes, "## 2026-11-10\n- 2350 late line\n").unwrap();

    let first = run_note(
        &test_tools.run(),
        "first line",
        &make_time("2026-11-11T00:05:00+00:00[UTC]"),
    )
    .unwrap();
    run_note(
        &test_tools.run(),
        "second line",
        &make_time("2026-11-11T00:10:00+00:00[UTC]"),
    )
    .unwrap();

    assert_eq!(first.lines, ["noted 0005"]);
    assert_eq!(
        fs::read_to_string(&notes).unwrap(),
        "## 2026-11-10\n- 2350 late line\n## 2026-11-11\n- 0005 first line\n- 0010 second line\n"
    );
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
