//! Tests of `hub auto`.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use hub::auto::{run_auto_approve, run_auto_check, run_auto_now, run_auto_todo};
use hub::decisions::adapters::AdapterStep::{self, Prepare, Run};
use hub::decisions::adapters::run_approval_adapter;
use hub::external::cards::{CardNote, OpenItem, Stage};
use hub::external::herdr::{AgentStatus, HerdrError};
use hub::shared::HubError;
use hub::shared::run_folder::RunFolder;
use hub::watch::news::{NextOptions, run_next};
use hub::watch::wake_after_job::{WaitRequest, run_wait};
use jiff::SignedDuration;
use serde_json::{Value, json};

use crate::common::{
    TempFolder, TestTools, make_agent, make_time, make_workspaces, read_script_calls,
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

/// Writes `run.md` for auto run 2 with run tier T1 and these lines under
/// `## Run`, then any further headings and their lines.
fn write_run_list(test_tools: &TestTools, run: &str, rest: &str) {
    fs::write(
        test_tools.run_path().join("run.md"),
        format!("# Auto run 2\n\nRun tier: T1\n\n## Run\n{run}\n{rest}"),
    )
    .unwrap();
}

/// The time of the first ask in the `run_auto_approve` tests.
const ASKED: &str = "2026-11-11T22:14:00+00:00[UTC]";
/// A later time, for an ask that follows the first.
const ASKED_LATER: &str = "2026-11-11T22:20:00+00:00[UTC]";

/// Writes a stand-in for pdev's `request` that exits with `exit_code`, as
/// the real one does for an answer, and returns its path. It writes no
/// `approved.md`.
fn write_request_answer(test_tools: &TestTools, exit_code: i32) -> PathBuf {
    test_tools.write_script("request", "", "", exit_code)
}

/// Writes a stand-in for pdev's `request` that saves the user's yes in the
/// folder it runs in, as `hub approval run` does, and exits 0. Returns its
/// path.
fn write_request_saying_yes(test_tools: &TestTools) -> PathBuf {
    let request = test_tools.path().join("request");
    let script = "#!/bin/sh\n\
                  { printf '# Auto run 2 approved\\n\\nApproved: 2026-11-11 22:14\\n\\n'\n\
                  cat run.md; } > approved.md\n";
    fs::write(&request, script).unwrap();
    fs::set_permissions(&request, fs::Permissions::from_mode(0o755)).unwrap();
    request
}

/// The run folder of the hub that asks, a `herdr-hub.*` folder apart from
/// the auto run's folder.
fn make_hub_run(test_tools: &TestTools) -> RunFolder {
    let folder = test_tools.path().join("herdr-hub.front");
    fs::create_dir_all(&folder).unwrap();
    RunFolder::open(&folder).unwrap()
}

/// Asks at `time` with the stand-in `request`, and returns hub's exit code
/// for an ask that left the run not approved.
fn ask_and_read_exit_code(test_tools: &TestTools, request: &Path, time: &str) -> Option<u8> {
    let hub_run = make_hub_run(test_tools);
    let now = make_time(time);
    let run = test_tools.run();
    match run_auto_approve(&test_tools.tools(), &run, &hub_run, request, &now) {
        Err(HubError::Exited { code, .. }) => Some(code),
        _ => None,
    }
}

/// Reads the request file `run_auto_approve` keeps in the run folder while
/// an answer is not read, as JSON, or `None` when the folder holds none.
fn read_request_file(test_tools: &TestTools) -> Option<Value> {
    let text = fs::read_to_string(test_tools.run_path().join("approval-request.json")).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

/// Saves the user's yes to the list in `run.md`, as `hub approval run`
/// does when the user answers after the command stopped waiting.
fn write_late_yes(test_tools: &TestTools) {
    let run_md = fs::read_to_string(test_tools.run_path().join("run.md")).unwrap();
    let approved = format!("# Auto run 2 approved\n\nApproved: 2026-11-11 22:30\n\n{run_md}");
    fs::write(test_tools.run_path().join("approved.md"), approved).unwrap();
}

/// Runs one `run_next` check for the hub whose run folder is `hub_run`, and
/// returns its line.
fn check_hub_next(test_tools: &TestTools, hub_run: &RunFolder) -> String {
    let options = NextOptions {
        timeout: Some(Duration::ZERO),
        poll: Duration::ZERO,
        json: false,
        process_id: 1,
        cwd: test_tools.path().to_owned(),
        start_reviews: false,
    };
    let outcome = run_next(&test_tools.tools(), hub_run, &options).unwrap();
    outcome.lines.join("\n")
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
    let request = write_request_answer(&test_tools, 3);
    let hub_run = make_hub_run(&test_tools);
    let now = make_time(ASKED);

    let result = run_auto_approve(
        &test_tools.tools(),
        &test_tools.run(),
        &hub_run,
        &request,
        &now,
    );

    assert!(matches!(result, Err(HubError::Usage(_))));
    assert!(read_script_calls(&request).is_empty());
}

/// `request` finds a saved request by its tool, its action and the bytes
/// of the request file. A rerun while the user has not answered must hand
/// over the same ones, or the user is asked twice and the first answer is
/// never read.
#[test]
fn run_auto_approve_reuses_request_until_answered() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    let request = write_request_answer(&test_tools, 3);

    let first_code = ask_and_read_exit_code(&test_tools, &request, ASKED);
    let first_filed = read_request_file(&test_tools).unwrap();
    let second_code = ask_and_read_exit_code(&test_tools, &request, ASKED_LATER);

    assert_eq!((first_code, second_code), (Some(3), Some(3)));
    assert_eq!(
        first_filed["run_md"],
        "# Auto run 2\n\nRun tier: T1\n\n## Run\n- DEMO-KB-001 demo: retry\n"
    );
    assert_eq!(read_request_file(&test_tools), Some(first_filed));
    for call in read_script_calls(&request) {
        assert_eq!(call[..2], ["hub-auto-run", "start-auto-run"]);
    }
}

/// pdev answers the same request with a saved no for four hours, the
/// `Expiry` of `pdev/internal/approval/record.go`. A user who said no and
/// then changes their mind must not wait that long, so the ask after a no
/// is a new request.
#[test]
fn run_auto_approve_asks_anew_after_no() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    let waiting = write_request_answer(&test_tools, 3);
    ask_and_read_exit_code(&test_tools, &waiting, ASKED);
    let declined_request = read_request_file(&test_tools);
    let declined = write_request_answer(&test_tools, 4);

    let declined_code = ask_and_read_exit_code(&test_tools, &declined, ASKED);
    let waiting = write_request_answer(&test_tools, 3);
    ask_and_read_exit_code(&test_tools, &waiting, ASKED_LATER);

    assert_eq!(declined_code, Some(4));
    let asked_anew = read_request_file(&test_tools);
    assert!(asked_anew.is_some());
    assert_ne!(asked_anew, declined_request);
}

/// The user approves the list on the card. After the hub edits `run.md`,
/// the older request shows a list that is no longer the run's, so the
/// next ask must file the new text.
#[test]
fn run_auto_approve_files_an_edited_list() {
    let test_tools = make_todo_cards(&["DEMO-KB-001", "DEMO-KB-002"]);
    write_run_list(
        &test_tools,
        "- DEMO-KB-001 demo: retry",
        "\n## Left out\n- DEMO-KB-002 demo: resume\n",
    );
    let request = write_request_answer(&test_tools, 3);
    ask_and_read_exit_code(&test_tools, &request, ASKED);
    write_run_list(
        &test_tools,
        "- DEMO-KB-001 demo: retry\n- DEMO-KB-002 demo: resume",
        "",
    );

    ask_and_read_exit_code(&test_tools, &request, ASKED_LATER);

    let filed = read_request_file(&test_tools).unwrap();
    assert_eq!(
        filed["run_md"],
        "# Auto run 2\n\nRun tier: T1\n\n## Run\n\
         - DEMO-KB-001 demo: retry\n- DEMO-KB-002 demo: resume\n"
    );
}

/// The hub starts the run on exit 0. Once `approved.md` exists and
/// `run.md` still holds the list the user approved, the command prints the
/// approval and asks nothing more, so the user is not asked twice.
#[test]
fn run_auto_approve_passes_approved_list_unasked() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    write_late_yes(&test_tools);
    let request = write_request_answer(&test_tools, 3);
    let hub_run = make_hub_run(&test_tools);
    let now = make_time(ASKED);
    let run = test_tools.run();

    let outcome = run_auto_approve(&test_tools.tools(), &run, &hub_run, &request, &now).unwrap();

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
    write_late_yes(&test_tools);
    write_run_list(
        &test_tools,
        "- DEMO-KB-001 demo: retry\n- DEMO-KB-002 demo: resume",
        "",
    );
    let request = write_request_answer(&test_tools, 3);
    let hub_run = make_hub_run(&test_tools);
    let now = make_time(ASKED);
    let run = test_tools.run();

    let result = run_auto_approve(&test_tools.tools(), &run, &hub_run, &request, &now);

    let exit_code = result.err().map(|error| error.exit_code());
    assert_eq!(exit_code, Some(2));
    assert!(read_script_calls(&request).is_empty());
}

/// The text `request` prints while the user has not answered, with the
/// request `id`.
fn make_waiting_message(id: &str) -> String {
    format!("request: still waiting for approval of {id}; it runs once approved\n")
}

/// Asks at `ASKED` with a stand-in `request` that prints `message` and
/// exits 3, and returns the line hub prints for the hub that asked.
fn ask_and_read_wait_line(test_tools: &TestTools, message: &str) -> String {
    let request = test_tools.write_script("request", "", message, 3);
    let hub_run = make_hub_run(test_tools);
    let now = make_time(ASKED);
    let run = test_tools.run();
    match run_auto_approve(&test_tools.tools(), &run, &hub_run, &request, &now) {
        Err(HubError::Exited { code: 3, next_step }) => next_step,
        other => panic!("the ask did not end at exit 3: {other:?}"),
    }
}

/// Hub cannot tell whether a popup or a phone question reached the user.
/// While no answer is there, the line must give the command the user
/// answers with in a terminal, or a request that reached nobody waits
/// until it expires.
#[test]
fn run_auto_approve_names_terminal_answer_command() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    let id = "0123456789abcdef".repeat(4);
    let message = make_waiting_message(&id);

    let line = ask_and_read_wait_line(&test_tools, &message);

    let answer_in_terminal = format!("answer in a terminal with pde-pr-approve {id}.");
    assert!(line.contains(&answer_in_terminal), "{line}");
}

/// Only `hub next` prints a yes that comes after the wait. A front hub,
/// the hub the user talks to, has none running before its first session
/// works. So the line must say to start one on the folder the ask is
/// recorded in, or the run sits idle after the yes.
#[test]
fn run_auto_approve_names_missing_hub_next() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    let message = make_waiting_message("demo-request");

    let line = ask_and_read_wait_line(&test_tools, &message);

    let start_hub_next = format!(
        "first start hub next --run {} in the background.",
        make_hub_run(&test_tools).path().display()
    );
    assert!(line.contains(&start_hub_next), "{line}");
}

/// The ask is recorded in the `--hub-run` folder, and only a `hub next`
/// there prints a later yes. No `hub next` runs in the auto run's own
/// folder, or in a folder that is no hub's run folder. Each must stop the
/// command before the user is asked, or the yes wakes no hub.
#[test]
fn run_auto_approve_refuses_wrong_hub_folder() {
    let cases = [
        (
            "auto-run-folder",
            "herdr-hub.auto2",
            "names the auto run's folder",
        ),
        ("no-run-folder", "notes", "is no hub's run folder"),
    ];

    for (name, hub_folder, says) in cases {
        let test_tools = make_todo_cards(&["DEMO-KB-001"]);
        let run_md = make_run_md(&["DEMO-KB-001 demo: retry"]);
        let auto_folder = make_auto_run_folder(test_tools.path(), "herdr-hub.auto2", &run_md);
        let hub_folder = test_tools.path().join(hub_folder);
        fs::create_dir_all(&hub_folder).unwrap();
        let auto_run = RunFolder::open(&auto_folder).unwrap();
        let hub_run = RunFolder::open(&hub_folder).unwrap();
        let request = write_request_answer(&test_tools, 3);
        let now = make_time(ASKED);

        let result = run_auto_approve(&test_tools.tools(), &auto_run, &hub_run, &request, &now);

        let Err(HubError::Usage(refusal)) = result else {
            panic!("{name}: the ask went on");
        };
        assert!(refusal.contains(says), "{name}: {refusal}");
        assert!(read_script_calls(&request).is_empty(), "{name}");
    }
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
    let hub_run = make_hub_run(&test_tools);
    let now = make_time(ASKED);
    let run = test_tools.run();

    let outcome = run_auto_approve(&test_tools.tools(), &run, &hub_run, &request, &now).unwrap();

    assert_eq!(outcome.lines, ["approved run 2: 1 cards"]);
}

/// The hub acts on the exit code alone, so each answer of `request` must
/// come out as its own code, and a failed program as 1.
#[test]
fn run_auto_approve_exit_follows_request_answer() {
    struct Case {
        name: &'static str,
        request_exit_code: i32,
        hub_exit_code: u8,
    }
    let cases = [
        Case {
            name: "program-failed",
            request_exit_code: 1,
            hub_exit_code: 1,
        },
        Case {
            name: "refused",
            request_exit_code: 2,
            hub_exit_code: 2,
        },
        Case {
            name: "no-answer-yet",
            request_exit_code: 3,
            hub_exit_code: 3,
        },
        Case {
            name: "declined",
            request_exit_code: 4,
            hub_exit_code: 4,
        },
        Case {
            name: "run-step-failed",
            request_exit_code: 5,
            hub_exit_code: 5,
        },
        Case {
            name: "run-step-cut-off",
            request_exit_code: 6,
            hub_exit_code: 6,
        },
    ];

    for case in cases {
        let test_tools = make_todo_cards(&["DEMO-KB-001"]);
        write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
        let request = write_request_answer(&test_tools, case.request_exit_code);

        let hub_exit_code = ask_and_read_exit_code(&test_tools, &request, ASKED);

        assert_eq!(hub_exit_code, Some(case.hub_exit_code), "{}", case.name);
    }
}

/// The request file must stay only while the same request can still be
/// answered. A file kept after the last answer makes every later ask read
/// that answer again, and the user is never asked anew. Exits 3 and 4 are
/// in `run_auto_approve_reuses_request_until_answered` and
/// `run_auto_approve_asks_anew_after_no`.
#[test]
fn run_auto_approve_keeps_request_while_answerable() {
    let cases = [
        ("program-failed", 1, true),
        ("refused", 2, false),
        ("run-step-failed", 5, false),
        ("run-step-cut-off", 6, false),
    ];

    for (name, request_exit_code, keeps_request) in cases {
        let test_tools = make_todo_cards(&["DEMO-KB-001"]);
        write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
        let request = write_request_answer(&test_tools, request_exit_code);

        ask_and_read_exit_code(&test_tools, &request, ASKED);

        let kept = read_request_file(&test_tools).is_some();
        assert_eq!(kept, keeps_request, "{name}");
    }
}

/// Writes a stand-in for `request` that pipes its folder and its request
/// file into the built `hub approval prepare`, saves the reply as
/// `prepared.json` in that folder and exits 3. Returns its path.
fn write_adapter_piping_request(test_tools: &TestTools) -> PathBuf {
    let request = test_tools.path().join("request");
    let script = format!(
        "#!/bin/sh\n\
         here=$(dirname \"$0\")\n\
         printf '{{\"protocol\":1,\"tool\":\"%s\",\"action\":\"%s\",\"directory\":\"%s\",\"input\":%s}}' \
         \"$1\" \"$2\" \"$PWD\" \"$(cat \"$3\")\" \
         | env -i HOME=\"$here\" PATH=/usr/bin:/bin \"{hub}\" approval prepare > prepared.json\n\
         exit 3\n",
        hub = env!("CARGO_BIN_EXE_hub"),
    );
    fs::write(&request, script).unwrap();
    fs::set_permissions(&request, fs::Permissions::from_mode(0o755)).unwrap();
    request
}

/// The real `request` sends the folder it ran in to `hub approval`, which
/// accepts only a `herdr-hub.*` run folder whose `run.md` holds the
/// request's text. The stand-in here pipes that folder and the request
/// file into the built `hub approval prepare`. A refusal there means no
/// auto run could ever be asked about.
#[test]
fn run_auto_approve_request_passes_adapter_prepare() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    // The built `hub` looks for run folders in `.local/state` under its home.
    let folder = test_tools.path().join(".local/state/herdr-hub.auto2");
    fs::create_dir_all(&folder).unwrap();
    let run_md = "# Auto run 2\n\nRun tier: T1\n\n## Run\n- DEMO-KB-001 demo: retry\n";
    fs::write(folder.join("run.md"), run_md).unwrap();
    // The stand-in hands what hub files on to the built adapter.
    let request = write_adapter_piping_request(&test_tools);
    let run = RunFolder::open(&folder).unwrap();
    let hub_run = make_hub_run(&test_tools);
    let now = make_time(ASKED);

    // Hub files the request, and the stand-in says the user has not answered.
    let result = run_auto_approve(&test_tools.tools(), &run, &hub_run, &request, &now);

    // The adapter refused nothing and built the card from the request file.
    assert!(matches!(result, Err(HubError::Exited { code: 3, .. })));
    let prepared = fs::read_to_string(folder.join("prepared.json")).unwrap();
    let reply: Value = serde_json::from_str(&prepared).unwrap();
    assert_eq!(reply["card"]["target"], "2", "{reply}");
    assert_eq!(reply["card"]["subject"], "T1, 1 card: DEMO-KB-001");
}

/// A user often says yes after the command stopped waiting, while the hub
/// rests or the user reads its pane. The hub's own `hub next` must then
/// name the approved run, once, or the run sits idle after the yes. The
/// same holds when the command ended with no answer read, as when an
/// agent's tool stops it during the wait.
#[test]
fn run_next_names_late_approval_once() {
    let cases = [("no-answer-yet", 3), ("stopped-before-answer", 1)];

    for (name, request_exit_code) in cases {
        let test_tools = make_todo_cards(&["DEMO-KB-001"]);
        write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
        let hub_run = make_hub_run(&test_tools);
        let request = write_request_answer(&test_tools, request_exit_code);
        ask_and_read_exit_code(&test_tools, &request, ASKED);
        let line_before_yes = check_hub_next(&test_tools, &hub_run);
        write_late_yes(&test_tools);

        let lines = [
            check_hub_next(&test_tools, &hub_run),
            check_hub_next(&test_tools, &hub_run),
        ];

        assert_eq!(line_before_yes, "timeout (hub -)", "{name}");
        let approved_line = format!(
            "auto run approved in {}; run hub auto approve again (hub -)",
            test_tools.run_path().display()
        );
        assert_eq!(lines, [approved_line.as_str(), "timeout (hub -)"], "{name}");
    }
}

/// The yes is `approved.md`. A hub that runs the command again, as when a
/// chat message from the user prompts it, reads the yes itself and starts
/// the run then. A `hub next` check that begins after that must print no
/// line for the same yes, or it wakes the hub for a run already started.
#[test]
fn run_next_skips_approval_the_hub_read() {
    let test_tools = make_todo_cards(&["DEMO-KB-001"]);
    write_run_list(&test_tools, "- DEMO-KB-001 demo: retry", "");
    let hub_run = make_hub_run(&test_tools);
    let request = write_request_answer(&test_tools, 3);
    ask_and_read_exit_code(&test_tools, &request, ASKED);
    write_late_yes(&test_tools);
    ask_and_read_exit_code(&test_tools, &request, ASKED_LATER);

    let line = check_hub_next(&test_tools, &hub_run);

    assert_eq!(line, "timeout (hub -)");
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
/// or questions yet.
fn write_approved_run(test_tools: &TestTools) {
    fs::write(
        test_tools.run_path().join("approved.md"),
        "# Auto run 2\n\n## Run\n- DEMO-KB-001 demo: retry\n",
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

/// The `run.md` of auto run 2 with run tier T1 and one line for each of
/// `card_lines` under `## Run`.
fn make_run_md(card_lines: &[&str]) -> String {
    let cards: String = card_lines
        .iter()
        .map(|line| format!("- {line}\n"))
        .collect();
    format!("# Auto run 2\n\nRun tier: T1\n\n## Run\n{cards}")
}

/// Makes the folder `name` in `runs_folder` with `run_md` as its `run.md`.
/// Returns its path with every link resolved, as pdev sends it.
fn make_auto_run_folder(runs_folder: &Path, name: &str, run_md: &str) -> PathBuf {
    let folder = runs_folder.join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("run.md"), run_md).unwrap();
    fs::canonicalize(folder).unwrap()
}

/// Sends one call to `hub approval` as pdev's `request` does for the auto
/// run folder at `folder`, at `2026-11-11 22:14` UTC, and returns the reply.
/// `body` is the request file for prepare, or the saved payload for run.
/// Hubs make their run folders in the folder above `folder`.
fn call_auto_adapter(folder: &Path, step: AdapterStep, body: Value) -> Value {
    let mut call = json!({
        "protocol": 1,
        "tool": "hub-auto-run",
        "action": "start-auto-run",
        "directory": folder,
        "request_id": "demo-request",
    });
    let key = match step {
        Prepare => "input",
        Run => "payload",
    };
    call[key] = body;
    let runs_folder = folder.parent().unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    let outcome = run_approval_adapter(step, &call.to_string(), runs_folder, &now).unwrap();
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// The card is all the user reads before a yes starts hours of work. The
/// phone shows the subject and no preview, so the tier and every card's
/// key stand there. The popup shows four preview rows of 37 columns, so
/// a longer list ends in a count of the cards left out.
#[test]
fn prepare_run_request_fits_popup_and_phone() {
    let test_tools = TestTools::new();
    let run_md = make_run_md(&[
        "DEMO-KB-001 demo: failed uploads retry by themselves",
        "DEMO-KB-002 demo: resume",
        "DEMO-KB-003 demo: export",
        "DEMO-KB-004 demo: import",
        "DEMO-KB-005 demo: search",
    ]);
    let folder = make_auto_run_folder(test_tools.path(), "herdr-hub.auto2", &run_md);

    let reply = call_auto_adapter(&folder, Prepare, json!({"run_md": run_md}));

    let card = &reply["card"];
    assert_eq!(card["action"], "start auto run", "{reply}");
    assert_eq!(card["target"], "2");
    assert_eq!(
        card["subject"],
        "T1, 5 cards: DEMO-KB-001, DEMO-KB-002, DEMO-KB-003, DEMO-KB-004, DEMO-KB-005"
    );
    assert_eq!(
        card["preview"]["text"],
        "DEMO-KB-001 demo: failed uploads r...\n\
         DEMO-KB-002 demo: resume\n\
         DEMO-KB-003 demo: export\n\
         (2 more cards; v shows all)"
    );
    assert_eq!(card["phone"], "ask");
    assert!(card["full"].as_str().unwrap().ends_with(&run_md));
}

/// The auto hub, the session that runs an approved run, starts workers
/// from `approved.md`. After a yes it must hold the list the card showed,
/// with the time and the request that approved it, so later sessions can
/// check the approval.
#[test]
fn write_approved_run_saves_the_list() {
    let test_tools = TestTools::new();
    let run_md = make_run_md(&["DEMO-KB-001 demo: retry"]);
    let folder = make_auto_run_folder(test_tools.path(), "herdr-hub.auto2", &run_md);
    let prepared = call_auto_adapter(&folder, Prepare, json!({"run_md": run_md}));

    let reply = call_auto_adapter(&folder, Run, prepared["payload"].clone());

    assert_eq!(reply["exit"], 0, "{reply}");
    assert_eq!(reply["output"], "approved run 2: 1 cards");
    assert_eq!(
        fs::read_to_string(folder.join("approved.md")).unwrap(),
        format!(
            "# Auto run 2 approved\n\nApproved: 2026-11-11 22:14\n\
             Approval request: demo-request\n\n{run_md}"
        )
    );
}

/// The user approves the list on the card. A `run.md` edited after the
/// ask is a list the user never saw, so a yes to the older request must
/// start nothing.
#[test]
fn write_approved_run_refuses_edited_list() {
    let test_tools = TestTools::new();
    let run_md = make_run_md(&["DEMO-KB-001 demo: retry"]);
    let folder = make_auto_run_folder(test_tools.path(), "herdr-hub.auto2", &run_md);
    let prepared = call_auto_adapter(&folder, Prepare, json!({"run_md": run_md}));
    let edited = make_run_md(&["DEMO-KB-001 demo: retry", "DEMO-KB-002 demo: resume"]);
    fs::write(folder.join("run.md"), edited).unwrap();

    let reply = call_auto_adapter(&folder, Run, prepared["payload"].clone());

    assert_eq!(reply["exit"], 1, "{reply}");
    assert_eq!(reply["unchanged"], true);
    assert!(!folder.join("approved.md").exists());
}

/// Any agent can write a request file, so the prepare step checks each one
/// itself. A list with no tier cannot show the tier the user approves. A
/// folder that is no run folder would put an `approved.md` where no hub
/// made one. A second yes to a run already approved would replace its
/// `approved.md`.
#[test]
fn prepare_run_request_refuses_bad_requests() {
    struct Case {
        name: &'static str,
        folder: &'static str,
        run_md: String,
        /// The `approved.md` the folder holds before the call, if any.
        approved_md: Option<&'static str>,
        says: &'static str,
    }
    let listed = make_run_md(&["DEMO-KB-001 demo: retry"]);
    let cases = [
        Case {
            name: "no-tier",
            folder: "herdr-hub.auto2",
            run_md: listed.replace("Run tier: T1\n\n", ""),
            approved_md: None,
            says: "run.md lacks its run tier",
        },
        Case {
            name: "no-run-folder",
            folder: "notes",
            run_md: listed.clone(),
            approved_md: None,
            says: "is no run folder",
        },
        Case {
            name: "already-approved",
            folder: "herdr-hub.auto2",
            run_md: listed.clone(),
            approved_md: Some("# Auto run 2 approved\n"),
            says: "the run is already approved",
        },
    ];

    for case in cases {
        let test_tools = TestTools::new();
        let folder = make_auto_run_folder(test_tools.path(), case.folder, &case.run_md);
        if let Some(approved_md) = case.approved_md {
            fs::write(folder.join("approved.md"), approved_md).unwrap();
        }
        let request = json!({"run_md": case.run_md});

        let reply = call_auto_adapter(&folder, Prepare, request);

        let refusal = reply["refused"].as_str().unwrap_or_default();
        assert!(refusal.contains(case.says), "{}: {reply}", case.name);
        assert_eq!(reply.get("card"), None, "{}", case.name);
    }
}

/// The hub acts on the exit code of `hub auto approve` alone. Its two
/// folder flags must reach the command, and the exit code of `request`
/// must reach the process, or a no reads as a failed program.
#[test]
fn hub_auto_approve_exits_with_request_code() {
    let folder = TempFolder::new();
    let runs_folder = folder.path().join(".local/state");
    let auto_run = runs_folder.join("herdr-hub.auto2");
    let hub_run = runs_folder.join("herdr-hub.front");
    fs::create_dir_all(&auto_run).unwrap();
    fs::create_dir_all(&hub_run).unwrap();
    let run_md = "# Auto run 2\n\nRun tier: T1\n\n## Run\n- DEMO-KB-001 demo: retry\n";
    fs::write(auto_run.join("run.md"), run_md).unwrap();
    let listed = r#"[{"key":"DEMO-KB-001","stage":"todo","project":"Demo","title":"Retry"}]"#;
    folder.write_script("card", listed, "", 0);
    // The stand-in `request` says the user said no.
    folder.write_script("request", "", "", 4);

    let output = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["auto", "approve", "--run"])
        .arg(&auto_run)
        .arg("--hub-run")
        .arg(&hub_run)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env("HOME", folder.path())
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(4), "{stderr}");
}
