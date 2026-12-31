//! Tests of `hub auto`.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use hub::auto::{run_auto_approve, run_auto_check, run_auto_now, run_auto_todo};
use hub::external::cards::{CardNote, OpenItem, Stage};
use hub::external::herdr::{AgentStatus, HerdrError};
use hub::shared::HubError;
use hub::shared::run_folder::RunFolder;
use hub::watch::wake_after_job::{WaitRequest, run_wait};
use jiff::SignedDuration;
use serde_json::Value;

use crate::commands::decisions::write_fake_request;
use crate::common::{
    TempFolder, TestTools, make_agent, make_run_md, make_time, make_workspaces, read_script_calls,
};

/// The time `run_auto_now` runs at in these tests, in UTC so the times
/// it prints do not depend on the machine.
const NOW: &str = "2026-11-20T15:00:00+00:00[UTC]";

/// Doubles whose cards ready to start are these keys, each with a
/// note, and an empty run folder.
fn make_todo_cards(keys: &[&str]) -> TestTools {
    let mut test_tools = TestTools::new();
    for key in keys {
        test_tools.cards.todo.push((*key).to_owned());
        test_tools
            .cards
            .stages
            .insert((*key).to_owned(), Stage::Todo);
        test_tools.cards.card_notes.insert(
            (*key).to_owned(),
            CardNote {
                title: "Retry failed uploads".to_owned(),
                project: "Demo".to_owned(),
                ..CardNote::default()
            },
        );
    }
    test_tools
}

/// Writes `run.md` as `make_run_md` makes it, with `run` as the lines
/// under `## Run`, then any further headings and their lines.
fn write_run_list(test_tools: &TestTools, run: &str, rest: &str) {
    let run_md = format!("{}{run}\n{rest}", make_run_md(&[]));
    fs::write(test_tools.run_path().join("run.md"), run_md).unwrap();
}

/// The time of the first ask in the `run_auto_approve` tests.
const ASKED: &str = "2026-11-11T22:14:00+00:00[UTC]";
/// A later time, for an ask that follows the first.
const ASKED_LATER: &str = "2026-11-11T22:20:00+00:00[UTC]";

/// Writes a stand-in for pdev's `request` that saves the user's yes in the
/// folder it runs in, as `hub approval run` does, and exits 0. Returns its
/// path.
fn write_request_saying_yes(test_tools: &TestTools) -> PathBuf {
    let script = "#!/bin/sh\n\
                  { printf '# Auto run 2 approved\\n\\nApproved: 2026-11-11 22:14\\n\\n'\n\
                  cat run.md; } > approved.md\n";
    test_tools.write_executable("request", script)
}

/// Asks at `time` with the stand-in `request`, and returns hub's exit code
/// for an ask that left the run not approved.
fn ask_and_read_exit_code(test_tools: &TestTools, request: &Path, time: &str) -> u8 {
    let now = make_time(time);
    let run = test_tools.run();
    match run_auto_approve(&test_tools.tools(), &run, request, &now) {
        Err(HubError::Exited { code, .. }) => code,
        other => panic!("the ask did not end with an exit code: {other:?}"),
    }
}

/// Reads the request file `run_auto_approve` keeps in the run folder while
/// an answer is not read, as JSON, or `None` when the folder holds none.
fn read_request_file(test_tools: &TestTools) -> Option<Value> {
    let text = fs::read_to_string(test_tools.run_path().join("approval-request.json")).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

/// The AI model sorts the cards ready to start from `todo.md` alone,
/// so a card left out or cut short is sorted on a guess. A card with
/// no project shows `-` rather than an empty line.
#[test]
fn run_auto_todo_describes_each_todo_card() {
    let mut test_tools = TestTools::new();
    test_tools.cards.todo = vec!["DEMO-KB-001".to_owned(), "DEMO-KB-002".to_owned()];
    test_tools.cards.card_notes = [
        (
            "DEMO-KB-001".to_owned(),
            CardNote {
                title: "Retry failed uploads".to_owned(),
                project: "Demo".to_owned(),
                criteria: vec![
                    "- Uploads fail on a slow link.".to_owned(),
                    "- [ ] A failed upload retries.".to_owned(),
                ],
                ..CardNote::default()
            },
        ),
        (
            "DEMO-KB-002".to_owned(),
            CardNote {
                title: "Plug in the new disk".to_owned(),
                ..CardNote::default()
            },
        ),
    ]
    .into();

    let outcome = run_auto_todo(&test_tools.tools(), &test_tools.run()).unwrap();

    let expected = "## DEMO-KB-001 Retry failed uploads\n\
                    Project: Demo\n\
                    - Uploads fail on a slow link.\n\
                    - [ ] A failed upload retries.\n\
                    \n\
                    ## DEMO-KB-002 Plug in the new disk\n\
                    Project: -\n";
    assert_eq!(outcome.lines.join("\n") + "\n", expected);
    assert_eq!(
        fs::read_to_string(test_tools.run_path().join("todo.md")).unwrap(),
        expected
    );
}

/// The auto hub reads this output to fix `run.md` before the user sees
/// it. A problem left out of the output goes to the user's briefing
/// unfixed, and a wrong card count misstates what the run works.
#[test]
fn run_auto_check_prints_problems_or_count() {
    struct Case {
        name: &'static str,
        run: &'static str,
        rest: &'static str,
        expected: Result<&'static str, &'static str>,
    }
    let cases = [
        Case {
            name: "complete",
            run: "- DEMO-KB-001 demo: retry",
            rest: "\n## Needs your hands\n- DEMO-KB-002 demo: plug in a disk\n",
            expected: Ok("run 2: 1 cards to run"),
        },
        Case {
            name: "problems",
            run: "- DEMO-KB-001 demo: retry\n\
                  - DEMO-KB-001 demo: retry\n\
                  - DEMO-KB-009 demo: export",
            rest: "",
            expected: Err("DEMO-KB-001 is listed more than once\n\
                           DEMO-KB-009 is not on the board\n\
                           todo card DEMO-KB-002 is missing from run.md"),
        },
    ];

    for case in cases {
        let test_tools = make_todo_cards(&["DEMO-KB-001", "DEMO-KB-002"]);
        write_run_list(&test_tools, case.run, case.rest);

        let printed = match run_auto_check(&test_tools.tools(), &test_tools.run()) {
            Ok(outcome) => Ok(outcome.lines.join("\n")),
            Err(HubError::NotDone(problems)) => Err(problems),
            Err(error) => panic!("{}: {error}", case.name),
        };

        let expected = case.expected.map(str::to_owned).map_err(str::to_owned);
        assert_eq!(printed, expected, "{}", case.name);
    }
}

/// The approval card shows the run's tier, and `hub approval` refuses a
/// list with none. The check must name the missing line, or the hub briefs
/// the user on a run whose ask is then refused.
#[test]
fn run_auto_check_names_missing_tier() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    let no_tier = "# Auto run 2\n\n## Run\n- DEMO-KB-001 demo: retry\n";
    fs::write(test_tools.run_path().join("run.md"), no_tier).unwrap();

    let result = run_auto_check(&test_tools.tools(), &test_tools.run());

    let Err(HubError::NotDone(problems)) = result else {
        panic!("the check passed a list with no tier");
    };
    assert!(
        problems.starts_with("run.md lacks its run tier"),
        "{problems}"
    );
}

/// The user approves what the card shows and trusts the hub that each
/// card may run. A card the user has not refined must stop the ask before
/// it reaches the user.
#[test]
fn run_auto_approve_stops_when_list_fails() {
    let mut test_tools = make_todo_cards(&["DEMO-KB-001"]);
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Draft);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    let request = test_tools.write_script("request", "", "", 3);
    let now = make_time(ASKED);

    let result = run_auto_approve(&test_tools.tools(), &test_tools.run(), &request, &now);

    assert!(matches!(result, Err(HubError::Usage(_))));
    assert!(read_script_calls(&request).is_empty());
}

/// `request` finds a saved request by the bytes of the request. A rerun
/// while the user has not answered must hand over the same bytes, or the
/// user is asked twice. After the hub edits `run.md`, the older request
/// shows a list that is no longer the run's, so the next ask files the
/// new text.
#[test]
fn run_auto_approve_files_edited_list_as_new_ask() {
    let test_tools = make_todo_cards(&["DEMO-KB-001", "DEMO-KB-002"]);
    write_run_list(
        &test_tools,
        "- DEMO-KB-001 demo: retry",
        "\n## Left out\n- DEMO-KB-002 demo: resume\n",
    );
    let request = test_tools.write_script("request", "", "", 3);
    ask_and_read_exit_code(&test_tools, &request, ASKED);
    let first_filed = read_request_file(&test_tools);

    ask_and_read_exit_code(&test_tools, &request, ASKED_LATER);
    let rerun_filed = read_request_file(&test_tools);
    write_run_list(
        &test_tools,
        "- DEMO-KB-001 demo: retry\n- DEMO-KB-002 demo: resume",
        "",
    );
    ask_and_read_exit_code(&test_tools, &request, ASKED_LATER);

    assert_eq!(rerun_filed, first_filed);
    let filed = read_request_file(&test_tools).unwrap();
    let edited = make_run_md(&["DEMO-KB-001 demo: retry", "DEMO-KB-002 demo: resume"]);
    assert_eq!(filed["run_md"], edited);
}

/// The hub starts the run on exit 0. Once `approved.md` exists and
/// `run.md` still holds the list the user approved, the command prints the
/// approval and asks nothing more, so the user is not asked twice.
#[test]
fn run_auto_approve_passes_approved_list_unasked() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    write_approved_run(&test_tools);
    let request = test_tools.write_script("request", "", "", 3);
    let now = make_time(ASKED);
    let run = test_tools.run();

    let outcome = run_auto_approve(&test_tools.tools(), &run, &request, &now).unwrap();

    assert_eq!(outcome.lines, ["approved run 2: 1 cards"]);
    assert!(read_script_calls(&request).is_empty());
}

/// Once `approved.md` exists the command asks nothing more. A `run.md`
/// edited after the yes is a list the user never saw, so the command must
/// exit 2 and ask nothing, or the hub would start that list on exit 0.
#[test]
fn run_auto_approve_refuses_edited_list_unasked() {
    let test_tools = make_todo_cards(&["DEMO-KB-001", "DEMO-KB-002"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    write_approved_run(&test_tools);
    write_run_list(
        &test_tools,
        "- DEMO-KB-001 demo: retry\n- DEMO-KB-002 demo: resume",
        "",
    );
    let request = test_tools.write_script("request", "", "", 3);
    let now = make_time(ASKED);
    let run = test_tools.run();

    let result = run_auto_approve(&test_tools.tools(), &run, &request, &now);

    let exit_code = result.err().map(|error| error.exit_code());
    assert_eq!(exit_code, Some(2));
    assert!(read_script_calls(&request).is_empty());
}

/// A user who answers inside the wait expects the run to start at once.
/// `request` then exits 0 after `hub approval run` wrote `approved.md`.
/// The command must print the approval, since the hub starts the run on
/// exit 0 only.
#[test]
fn run_auto_approve_reads_yes_inside_wait() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    let request = write_request_saying_yes(&test_tools);
    let now = make_time(ASKED);
    let run = test_tools.run();

    let outcome = run_auto_approve(&test_tools.tools(), &run, &request, &now).unwrap();

    assert_eq!(outcome.lines, ["approved run 2: 1 cards"]);
}

/// The real `request` sends the folder it ran in and the request to
/// `hub approval`, which accepts only a `herdr-hub.*` run folder whose
/// `run.md` holds the request's text. A refusal there means no auto run
/// could ever be asked about.
#[test]
fn run_auto_approve_files_request_adapter_accepts() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    // The built `hub` looks for run folders in `.local/state` under its home.
    let folder = test_tools.path().join(".local/state/herdr-hub.auto2");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("run.md"),
        make_run_md(&["DEMO-KB-001 demo: retry"]),
    )
    .unwrap();
    let request = write_fake_request(&test_tools);
    let run = RunFolder::open(&folder).unwrap();
    let now = make_time(ASKED);

    let code = match run_auto_approve(&test_tools.tools(), &run, &request, &now) {
        Err(HubError::Exited { code, .. }) => code,
        other => panic!("the ask did not end with an exit code: {other:?}"),
    };

    let prepared = fs::read_to_string(folder.join("prepared.json")).unwrap();
    assert_eq!(code, 3, "{prepared}");
    let reply: Value = serde_json::from_str(&prepared).unwrap();
    assert_eq!(reply["card"]["target"], "2", "{reply}");
}

/// The hub the user talks to once answered "status update" with
/// "nothing new" while four cards were finished and a question
/// waited.
/// Each run card's line comes from the files instead, not from the
/// hub's memory. A card under another heading gets no line, and its
/// open question belongs to no run card, so it is left out.
#[test]
fn run_auto_now_writes_brief_from_files() {
    let mut test_tools = TestTools::new();
    for (key, title) in [
        ("DEMO-KB-002", "Which command name?"),
        ("DEMO-KB-004", "Which disk?"),
    ] {
        test_tools
            .cards
            .stages
            .insert(key.to_owned(), Stage::Active);
        test_tools.cards.card_notes.insert(
            key.to_owned(),
            CardNote {
                open_questions: vec![make_item(title)],
                ..CardNote::default()
            },
        );
    }
    let run_path = test_tools.run_path();
    fs::write(
        run_path.join("approved.md"),
        "# Auto run 2 approved\n\nApproval request: demo-request\n\n\
         # Auto run 2\n\n## Run\n\
         - DEMO-KB-001 demo: retry\n\
         - DEMO-KB-002 demo: resize\n\
         - DEMO-KB-003 demo: export\n\n\
         ## Needs your hands\n- DEMO-KB-004 demo: plug in a disk\n",
    )
    .unwrap();
    fs::write(
        run_path.join("status-demo-kb-001-auto.md"),
        "\nPR #12 opened; waiting for the user's review.\nMore.\n",
    )
    .unwrap();

    let outcome = run_auto_now(&test_tools.tools(), &test_tools.run(), &make_time(NOW)).unwrap();

    let expected = "Auto run 2\n\
                    DEMO-KB-001: PR #12 opened; waiting for the user's review.\n\
                    DEMO-KB-002 (needs you): not started\n\
                    DEMO-KB-003: not started\n\
                    Questions for you: 1\n\
                    - DEMO-KB-002 Q1, asked 2026-11-24 Which command name?\n";
    assert_eq!(outcome.lines.join("\n") + "\n", expected);
    assert_eq!(
        fs::read_to_string(run_path.join("brief-now.md")).unwrap(),
        expected
    );
}

/// The auto hub runs `run_auto_now` first, so a run the user never
/// approved stops with exit 3 before any worker starts.
#[test]
fn run_auto_now_stops_without_approval() {
    let test_tools = TestTools::new();
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");

    let result = run_auto_now(&test_tools.tools(), &test_tools.run(), &make_time(NOW));

    assert!(matches!(result, Err(HubError::NotDone(_))));
    assert!(!test_tools.run_path().join("brief-now.md").exists());
}

/// An approved auto run 2 with one card, `DEMO-KB-001`, and no status
/// or questions yet. It ends with the same `run.md` as
/// `write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "")` writes.
fn write_approved_run(test_tools: &TestTools) {
    fs::write(
        test_tools.run_path().join("approved.md"),
        format!(
            "# Auto run 2 approved\n\n{}",
            make_run_md(&["DEMO-KB-001 demo: retry"])
        ),
    )
    .unwrap();
}

/// The auto hub runs `run_auto_now` at each start, and its run's
/// workspace once sat at the bottom of the sidebar because nothing ran
/// `run_gather`. The front hub prints the output word for word, so a
/// working gather adds no line to it.
#[test]
fn run_auto_now_gathers_hubs_silently() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("auto-hub-1", AgentStatus::Working)];
    test_tools.herdr.workspaces = make_workspaces(&["w2", "w1"]);
    write_approved_run(&test_tools);

    let outcome = run_auto_now(&test_tools.tools(), &test_tools.run(), &make_time(NOW)).unwrap();

    assert_eq!(
        *test_tools.herdr.moves.borrow(),
        [(vec!["w1".to_owned()], "w2".to_owned())]
    );
    assert_eq!(
        outcome.lines,
        [
            "Auto run 2",
            "DEMO-KB-001: not started",
            "Questions for you: 0"
        ]
    );
}

/// The brief is how the user learns where the run stands, so a Herdr
/// that cannot be reached must not hide it. The warning line goes to
/// the output only, never into `brief-now.md`.
#[test]
fn run_auto_now_prints_brief_when_herdr_fails() {
    let test_tools = TestTools::new();
    test_tools.herdr.fail_next(
        "list_agents",
        HerdrError::Failed("herdr is not running".to_owned()),
    );
    write_approved_run(&test_tools);

    let outcome = run_auto_now(&test_tools.tools(), &test_tools.run(), &make_time(NOW)).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "Auto run 2",
            "DEMO-KB-001: not started",
            "Questions for you: 0",
            "could not put the hubs on top: herdr is not running; hub gather tries again",
        ]
    );
    assert_eq!(
        fs::read_to_string(test_tools.run_path().join("brief-now.md")).unwrap(),
        "Auto run 2\nDEMO-KB-001: not started\nQuestions for you: 0\n"
    );
}

/// Writes the status file of card KEY's worker, last changed MINUTES
/// before `NOW`.
fn write_status(test_tools: &TestTools, key: &str, line: &str, minutes: i64) {
    let path = test_tools
        .run_path()
        .join(format!("status-{}-auto.md", key.to_lowercase()));
    fs::write(&path, format!("{line}\n")).unwrap();
    let changed = make_time(NOW)
        .checked_sub(SignedDuration::from_mins(minutes))
        .unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::from(changed.timestamp()))
        .unwrap();
}

/// Approves auto run 2 of three cards at 12:00 UTC. DEMO-KB-001 has
/// stopped at a pull request; DEMO-KB-002 parked on the question
/// `Which name?` with an idle worker; DEMO-KB-003 never started.
fn write_run_parked_on_question(test_tools: &mut TestTools) {
    fs::write(
        test_tools.run_path().join("approved.md"),
        "# Auto run 2 approved\n\nApproved: 2026-11-20 12:00\n\n# Auto run 2\n\n## Run\n\
         - DEMO-KB-001 demo: retry\n- DEMO-KB-002 demo: rename\n- DEMO-KB-003 demo: export\n",
    )
    .unwrap();
    write_status(test_tools, "DEMO-KB-001", "PR #12 open", 90);
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::InReview);
    write_status(test_tools, "DEMO-KB-002", "Parked on a question", 60);
    test_tools
        .herdr
        .agents
        .push(make_agent("demo-kb-002-auto", AgentStatus::Idle));
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-002".to_owned(), Stage::Active);
    test_tools.cards.card_notes.insert(
        "DEMO-KB-002".to_owned(),
        CardNote {
            open_questions: vec![make_item("Which name?")],
            ..CardNote::default()
        },
    );
}

/// An Open Questions item Q1 asked on 2026-11-24, with no later lines.
fn make_item(title: &str) -> OpenItem {
    OpenItem {
        number: 1,
        asked: Some("2026-11-24".parse().unwrap()),
        text: title.to_owned(),
        lines: Vec::new(),
    }
}

/// Returns the `STALLED` or `Run ended` lines `run_auto_now` ends
/// with, joined by newlines, if any.
fn run_and_read_stall_line(test_tools: &TestTools) -> Option<String> {
    let outcome = run_auto_now(&test_tools.tools(), &test_tools.run(), &make_time(NOW)).unwrap();
    let start = outcome
        .lines
        .iter()
        .position(|line| line.starts_with("STALLED") || line.starts_with("Run ended"))?;
    Some(outcome.lines[start..].join("\n"))
}

/// A run once sat stalled for three hours. One card waited on a
/// question, the card stacked on it could not start, and nothing told
/// the user. The brief must end with a `STALLED` line naming each card
/// that waits and why, broken at spaces to fit the user's 40-column
/// phone so no card key splits. A card's worker or the auto hub that works, or a
/// worker that waits on a job with `hub wait`, is progress, so no line
/// may appear then.
#[test]
fn run_auto_now_reports_stall_without_progress() {
    struct Case {
        name: &'static str,
        agent: Option<(&'static str, AgentStatus)>,
        waits: bool,
        expected: Option<&'static str>,
    }
    let cases = [
        Case {
            name: "stalled",
            agent: None,
            waits: false,
            expected: Some(
                "STALLED since 14:00: DEMO-KB-002, waits\n\
                 on your question DEMO-KB-002 Q1: Which\n\
                 name?; DEMO-KB-003, not started (1 of 3\n\
                 cards done)",
            ),
        },
        Case {
            name: "worker-working",
            agent: Some(("demo-kb-003-auto", AgentStatus::Working)),
            waits: false,
            expected: None,
        },
        Case {
            name: "auto-hub-working",
            agent: Some(("auto-hub-2", AgentStatus::Working)),
            waits: false,
            expected: None,
        },
        Case {
            name: "hub-wait",
            agent: None,
            waits: true,
            expected: None,
        },
    ];
    for case in cases {
        let mut test_tools = TestTools::new();
        write_run_parked_on_question(&mut test_tools);
        if let Some((name, status)) = case.agent {
            test_tools.herdr.agents.push(make_agent(name, status));
        }
        if case.waits {
            let request = WaitRequest {
                name: "demo-kb-002-auto".parse().unwrap(),
                pid: None,
                file: Some(test_tools.path().join("tests.log")),
                deadline_minutes: 120,
            };
            run_wait(&test_tools.run(), &request, &make_time(NOW)).unwrap();
        }

        let line = run_and_read_stall_line(&test_tools);

        assert_eq!(line.as_deref(), case.expected, "{}", case.name);
    }
}

/// A stalled card can wait on several questions, and the user must see
/// each one in the alert, or one stays unanswered while the run sits.
#[test]
fn run_auto_now_stall_names_every_question() {
    let mut test_tools = TestTools::new();
    write_run_parked_on_question(&mut test_tools);
    let second = OpenItem {
        number: 3,
        asked: Some("2026-11-25".parse().unwrap()),
        text: "Deploy?".to_owned(),
        lines: Vec::new(),
    };
    let note = test_tools.cards.card_notes.get_mut("DEMO-KB-002").unwrap();
    note.open_questions.push(second);

    let line = run_and_read_stall_line(&test_tools);

    assert_eq!(
        line.as_deref(),
        Some(
            "STALLED since 14:00: DEMO-KB-002, waits\n\
             on your questions DEMO-KB-002 Q1: Which\n\
             name? and Q3: Deploy?; DEMO-KB-003, not\n\
             started (1 of 3 cards done)",
        ),
    );
}

/// The auto-run skill ends a run when every card stopped, at a pull
/// request or a question, and the auto hub then sends its end brief.
/// Such a run must say it ended, never `STALLED`, or the phone would
/// buzz each hour after every run that ends on a question.
#[test]
fn run_auto_now_reports_end_not_stall() {
    let cases = [
        (
            "all-done",
            "Run ended: every card stopped at a pull\nrequest",
        ),
        ("brief-sent", "Run ended: the auto hub sent its end\nbrief"),
    ];
    for (name, expected) in cases {
        let mut test_tools = TestTools::new();
        write_run_parked_on_question(&mut test_tools);
        if name == "all-done" {
            test_tools.cards.card_notes.clear();
            for key in ["DEMO-KB-002", "DEMO-KB-003"] {
                write_status(&test_tools, key, "PR open", 60);
                test_tools
                    .cards
                    .stages
                    .insert(key.to_owned(), Stage::InReview);
            }
        } else {
            let brief = test_tools.run_path().join("report-auto-hub-2.md");
            fs::write(brief, "End brief\n").unwrap();
        }

        let line = run_and_read_stall_line(&test_tools);

        assert_eq!(line.as_deref(), Some(expected), "{name}");
    }
}

/// The hub acts on the exit code of `hub auto approve` alone. Its folder
/// flag must reach the command, and the exit code of `request` must reach
/// the process, or a no reads as a failed program.
#[test]
fn hub_auto_approve_exits_with_request_code() {
    let folder = TempFolder::new();
    let runs_folder = folder.path().join(".local/state");
    let auto_run = runs_folder.join("herdr-hub.auto2");
    fs::create_dir_all(&auto_run).unwrap();
    let run_md = make_run_md(&["DEMO-KB-001 demo: retry"]);
    fs::write(auto_run.join("run.md"), run_md).unwrap();
    let listed = r#"[{"key":"DEMO-KB-001","stage":"todo","project":"Demo","title":"Retry"}]"#;
    folder.write_script("card", listed, "", 0);
    // The stand-in `request` says the user said no.
    folder.write_script("request", "", "", 4);

    let output = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["auto", "approve", "--run"])
        .arg(&auto_run)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env("HOME", folder.path())
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(4), "{stderr}");
}
