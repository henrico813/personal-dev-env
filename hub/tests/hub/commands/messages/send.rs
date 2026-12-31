//! Tests of `hub send`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hub::external::herdr::{Agent, AgentStatus, HerdrCode, Workspace};
use hub::shared::HubError;
use serde_json::Value;

use crate::commands::messages::{list_send_files, read_send_file, send};
use crate::commands::sessions::{WORKER, park_worker, send_to_worker};
use crate::commands::{make_invocation, run_hub};
use crate::common::{
    TempFolder, TestTools, make_agent, make_refusal, read_events, read_script_calls,
    write_opencode_session,
};

/// `--machine east` labels a held message, so `hub next` sends it
/// through that machine's Herdr. Without the label it goes to a
/// session of the same name on this machine.
#[test]
fn send_keeps_machine_on_held_message() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];
    let run = test_tools.run_path();
    let args = [
        "--machine",
        "east",
        "send",
        "docs-fix",
        "Rebase on main.",
        "--run",
        run.to_str().unwrap(),
    ];

    let lines = run_hub(&make_invocation(&test_tools), &args).unwrap();

    assert!(lines[0].starts_with("held docs-fix"), "{lines:?}");
    let held: Vec<Value> = fs::read_dir(run.join("sends"))
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .map(|text| serde_json::from_str(&text).unwrap())
        .collect();
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0]["machine"], "east");
}

/// Tells whether WORKER still has a parked record.
fn has_parked_record(test_tools: &TestTools) -> bool {
    test_tools
        .state_folder()
        .join(format!("hub/parked/{WORKER}.json"))
        .exists()
}

/// A message to a parked worker, such as review comments, must reach
/// the same session in its own folder, with `HUB_RUN` set so its
/// report reaches this hub. A wrong ID starts an empty session that
/// knows nothing of the work, and a record left behind reopens it
/// twice.
#[test]
fn run_send_reopens_parked_session() {
    let mut test_tools = TestTools::new();
    park_worker(&mut test_tools, "ses_007");
    test_tools.herdr.workspaces = vec![Workspace {
        workspace_id: "w2".to_owned(),
        label: "DEMO-KB-007 impl".to_owned(),
    }];

    let outcome = send_to_worker(&test_tools, "Review comments are in.").unwrap();

    assert_eq!(
        outcome.lines,
        ["reopening demo-kb-007-impl; held until it starts"]
    );
    let created = test_tools.herdr.created_tabs.borrow();
    let (workspace_id, place) = &created[0];
    assert_eq!(workspace_id, "w2");
    assert_eq!(place.label, WORKER);
    assert_eq!(place.cwd, PathBuf::from("/home/u/wt/demo-kb-007"));
    assert_eq!(
        place.env,
        [(
            "HUB_RUN".to_owned(),
            test_tools.run().path().display().to_string()
        )]
    );
    let started = test_tools.herdr.started.borrow();
    assert_eq!(started[0].pane_id, "w2:p-demo-kb-007-impl");
    assert_eq!(started[0].args, ["--session", "ses_007", "--auto"]);
    assert_eq!(started[0].kind, "opencode");
    assert!(!has_parked_record(&test_tools));
    let events = read_events(&test_tools.run_path());
    let kinds: Vec<&str> = events
        .iter()
        .map(|event| event["event"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["held", "reopened"]);
}

/// Herdr may close a workspace with its last tab, so a parked worker's
/// workspace is often gone. Reopening must then make the workspace
/// again under its old label, or every such session cannot reopen.
#[test]
fn run_send_makes_workspace_when_none_left() {
    let mut test_tools = TestTools::new();
    park_worker(&mut test_tools, "ses_007");

    send_to_worker(&test_tools, "Review comments are in.").unwrap();

    let created = test_tools.herdr.created_workspaces.borrow();
    assert_eq!(created[0].label, "DEMO-KB-007 impl");
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
    assert_eq!(
        test_tools.herdr.started.borrow()[0].pane_id,
        "new:p-DEMO-KB-007 impl"
    );
}

/// `opencode --session` with an ID it lacks quietly starts an empty
/// session. A record whose session is gone must start nothing and keep
/// the record, and the message stays held for the hub to see.
#[test]
fn run_send_starts_nothing_for_unknown_session() {
    let mut test_tools = TestTools::new();
    park_worker(&mut test_tools, "ses_007");
    let other = test_tools.path().join("other.db");
    write_opencode_session(&other, "ses_other", Path::new("/home/u"));
    fs::rename(other, test_tools.build_opencode_path()).unwrap();

    let error = send_to_worker(&test_tools, "Review comments are in.").unwrap_err();

    assert_eq!(
        error.to_string(),
        "held demo-kb-007-impl, but not sent demo-kb-007-impl: the session is not in the database"
    );
    assert!(test_tools.herdr.started.borrow().is_empty());
    assert!(has_parked_record(&test_tools));
}

/// A launcher that ignored `--session` starts a new, empty session
/// under the worker's name. The hub must close that tab and keep the
/// record, or the held message lands in a session that knows nothing.
/// The tab it closes is the one the reopen made.
#[test]
fn run_send_closes_tab_of_other_session() {
    let mut test_tools = TestTools::new();
    park_worker(&mut test_tools, "ses_new");
    test_tools.herdr.after_start[0].pane_id = "new:p-DEMO-KB-007 impl".to_owned();
    test_tools.herdr.after_start[0].tab_id = "new:t1".to_owned();

    let error = send_to_worker(&test_tools, "Review comments are in.").unwrap_err();

    assert!(
        error.to_string().ends_with("another session started"),
        "{error}"
    );
    assert_eq!(*test_tools.herdr.closed_tabs.borrow(), ["new:t1"]);
    assert!(has_parked_record(&test_tools));
}

/// Herdr learns a session ID only after OpenCode starts, so the first
/// read after a reopen may show none. Reopening must read again, or
/// every reopen closes its tab and says another session started.
#[test]
fn run_send_waits_for_session_id() {
    let mut test_tools = TestTools::new();
    park_worker(&mut test_tools, "ses_007");
    let resumed = test_tools.herdr.after_start[0].clone();
    test_tools.herdr.after_start = vec![
        Agent {
            session_id: None,
            ..resumed.clone()
        },
        resumed,
    ];

    let outcome = send_to_worker(&test_tools, "Review comments are in.").unwrap();

    assert_eq!(
        outcome.lines,
        ["reopening demo-kb-007-impl; held until it starts"]
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
    assert!(!has_parked_record(&test_tools));
}

/// A workspace label is matched by the whole card key, so the worker
/// for DEMO-KB-007 never reopens inside DEMO-KB-0071's workspace, where
/// the user would look for other work.
#[test]
fn run_send_skips_workspace_of_longer_key() {
    let mut test_tools = TestTools::new();
    park_worker(&mut test_tools, "ses_007");
    test_tools.herdr.workspaces = vec![Workspace {
        workspace_id: "w3".to_owned(),
        label: "DEMO-KB-0071 impl".to_owned(),
    }];

    send_to_worker(&test_tools, "Review comments are in.").unwrap();

    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
    let created = test_tools.herdr.created_workspaces.borrow();
    assert_eq!(created[0].label, "DEMO-KB-007 impl");
}

/// The hub sends long messages with `hub send NAME --file PATH`. If
/// the file's text stops reaching Herdr whole, the worker gets an empty
/// or wrong message.
#[test]
fn hub_send_reads_message_from_file() {
    let folder = TempFolder::new();
    let answer = r#"{"result":{"agent":{"name":"docs-fix","agent":"opencode",
        "agent_status":"idle","pane_id":"w4:p2","workspace_id":"w4","tab_id":"w4:t2",
        "focused":false,"state_change_seq":1288}}}"#;
    let script = folder.write_script("herdr", answer, "", 0);
    let run = folder.path().join("run");
    fs::create_dir(&run).unwrap();
    let file = folder.path().join("msg.md");
    fs::write(&file, "Rebase on main.\nThen push.\n").unwrap();

    // The child gets only these variables, so the user's own Herdr is
    // never reached.
    let output = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["send", "docs-fix", "--file"])
        .arg(&file)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env("HOME", folder.path())
        .env("HUB_RUN", &run)
        .env("HERDR_SOCKET_PATH", folder.path().join("herdr.sock"))
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let calls = read_script_calls(&script);
    let prompt = calls
        .iter()
        .find(|call| call.get(1).is_some_and(|word| word == "prompt"))
        .unwrap();
    assert_eq!(
        prompt[2..4],
        ["docs-fix", "hub: Rebase on main.\nThen push.\n"]
    );
}

/// OpenCode's input line holding a message it did not send.
const PASTED_SCREEN: &str = "  some output\n  ┃  [Pasted ~1 lines]\n";

/// A message to a working OpenCode worker goes at once, so it lands in
/// the same turn. Sending it twice makes the worker do the work twice,
/// and a file left behind would show it as unsure.
#[test]
fn run_send_prompts_free_session_once() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Working)];

    let outcome = send(
        &test_tools.tools(),
        &test_tools,
        "docs-fix",
        "Rebase on main.",
    )
    .unwrap();

    assert_eq!(outcome.lines, ["sent docs-fix"]);
    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [("docs-fix".to_owned(), "hub: Rebase on main.".to_owned())]
    );
    assert_eq!(
        list_send_files(&test_tools.run_path()),
        Vec::<String>::new()
    );
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "delivered");
    assert_eq!(events[0]["via"], "send");
}

/// A message to a free session still waits behind that session's older
/// held messages, and `hub send` says how many. Counting other
/// sessions' messages holds it for nothing and tells the hub a wrong
/// count.
#[test]
fn run_send_counts_older_messages_of_session() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("docs-fix", AgentStatus::Blocked),
        make_agent("notes-fix", AgentStatus::Blocked),
    ];
    send(&test_tools.tools(), &test_tools, "docs-fix", "First.").unwrap();
    send(&test_tools.tools(), &test_tools, "docs-fix", "Second.").unwrap();
    send(&test_tools.tools(), &test_tools, "notes-fix", "Check CI.").unwrap();
    test_tools.herdr.agents = vec![
        make_agent("docs-fix", AgentStatus::Idle),
        make_agent("notes-fix", AgentStatus::Blocked),
    ];

    let outcome = send(&test_tools.tools(), &test_tools, "docs-fix", "Third.").unwrap();

    assert_eq!(outcome.lines, ["held docs-fix: 2 older messages wait"]);
    assert_eq!(test_tools.herdr.prompts.borrow().len(), 0);
}

/// When Herdr fails, the text must stay on disk. After a timeout it may
/// have arrived, so it stays `.sending` and the hub checks the pane
/// before sending again. After a refusal it did not arrive, so it
/// becomes `.notsent` with the reason, ready to send again.
#[test]
fn run_send_keeps_text_when_herdr_fails() {
    struct Case {
        name: &'static str,
        code: HerdrCode,
        file: &'static str,
        event: &'static str,
        unsure: bool,
    }
    let cases = [
        Case {
            name: "unsure",
            code: HerdrCode::Timeout,
            file: "docs-fix.20261111-221400.1.sending",
            event: "unsure",
            unsure: true,
        },
        Case {
            name: "not-sent",
            code: HerdrCode::Other("agent_blocked".to_owned()),
            file: "docs-fix.20261111-221400.1.notsent",
            event: "not_sent",
            unsure: false,
        },
    ];

    for case in cases {
        let mut test_tools = TestTools::new();
        test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
        test_tools
            .herdr
            .fail_next("prompt", make_refusal(case.code));

        let error = send(
            &test_tools.tools(),
            &test_tools,
            "docs-fix",
            "Rebase on main.",
        )
        .unwrap_err();

        let run_path = test_tools.run_path();
        assert_eq!(list_send_files(&run_path), [case.file], "{}", case.name);
        let message = read_send_file(&run_path, case.file);
        assert_eq!(message["text"], "Rebase on main.", "{}", case.name);
        assert_eq!(
            read_events(&run_path)[0]["event"],
            case.event,
            "{}",
            case.name
        );
        match error {
            HubError::Unsure { .. } => assert!(case.unsure, "{}", case.name),
            HubError::NotSent { .. } => {
                assert!(!case.unsure, "{}", case.name);
                assert_eq!(message["reason"], "Herdr said no", "{}", case.name);
            }
            other => panic!("{}: {other:?}", case.name),
        }
    }
}

/// A message that may have arrived keeps its `.sending` file until the
/// hub checks the pane. A newer message in the same second must take
/// the next number, or claiming it later renames over that file and
/// the older text is lost.
#[test]
fn run_send_numbers_past_unsure_message() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    test_tools
        .herdr
        .fail_next("prompt", make_refusal(HerdrCode::Timeout));
    send(&test_tools.tools(), &test_tools, "docs-fix", "First.").unwrap_err();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];

    send(&test_tools.tools(), &test_tools, "docs-fix", "Second.").unwrap();

    assert_eq!(
        list_send_files(&test_tools.run_path()),
        [
            "docs-fix.20261111-221400.1.sending",
            "docs-fix.20261111-221400.2.held",
        ]
    );
}

/// A stalled prompt can leave the text pasted but not sent, and one
/// Enter sends it. Enter with nothing pasted, or in a pane the user
/// focused meanwhile, would send whatever the user typed instead. Enter
/// in a permission prompt that opened meanwhile would answer it.
#[test]
fn run_send_presses_enter_only_when_safe() {
    struct Case {
        name: &'static str,
        screen: &'static str,
        /// The agent as it is once the prompt was tried.
        after_prompt: Vec<Agent>,
        sent: bool,
    }
    let cases = [
        Case {
            name: "pasted-free",
            screen: PASTED_SCREEN,
            after_prompt: Vec::new(),
            sent: true,
        },
        Case {
            name: "nothing-pasted",
            screen: "  some output\n  ┃\n",
            after_prompt: Vec::new(),
            sent: false,
        },
        Case {
            name: "user-focused",
            screen: PASTED_SCREEN,
            after_prompt: vec![Agent {
                focused: true,
                ..make_agent("docs-fix", AgentStatus::Idle)
            }],
            sent: false,
        },
        Case {
            name: "blocked-meanwhile",
            screen: PASTED_SCREEN,
            after_prompt: vec![make_agent("docs-fix", AgentStatus::Blocked)],
            sent: false,
        },
    ];

    for case in cases {
        let mut test_tools = TestTools::new();
        test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
        test_tools.herdr.screens = [("docs-fix".to_owned(), case.screen.to_owned())].into();
        test_tools.herdr.after_prompt = case.after_prompt;
        test_tools
            .herdr
            .fail_next("prompt", make_refusal(HerdrCode::AgentPromptStalled));

        let result = send(
            &test_tools.tools(),
            &test_tools,
            "docs-fix",
            "Rebase on main.",
        );

        let pressed = test_tools.herdr.pressed.borrow().len();
        if case.sent {
            assert_eq!(result.unwrap().lines, ["sent docs-fix"], "{}", case.name);
            assert_eq!(pressed, 1, "{}", case.name);
        } else {
            let error = result.unwrap_err();
            assert!(
                matches!(error, HubError::Unsure { .. }),
                "{}: {error:?}",
                case.name
            );
            assert_eq!(pressed, 0, "{}", case.name);
        }
    }
}
