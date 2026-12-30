//! Tests of `hub next`.

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use hub::external::cards::{CardBoardCounts, CardNote, Stage};
use hub::external::herdr::{Agent, AgentKind, AgentStatus, HerdrCode, Pane};
use hub::messages::delivery::{SendRequest, run_send};
use hub::messages::timed::{AtRequest, Recipients, run_at};
use hub::sessions::closing::run_clean;
use hub::shared::{HubError, Tools};
use hub::watch::news::{NextOptions, run_next};
use hub::watch::wake_after_job::{WaitRequest, run_wait};
use serde_json::{Value, json};

use crate::commands::messages::{list_send_files, make_docs_fix_recipients, read_send_file, send};
use crate::commands::sessions::{WORKER, park_worker, send_to_worker};
use crate::commands::{make_invocation, run_hub};
use crate::common::{
    InMemoryHerdr, OpenCodeRow, TempFolder, TestTools, approve_rules, make_agent,
    make_opencode_session, make_refusal, make_time, read_events, write_opencode_db,
    write_opencode_session,
};

/// A `HUB_POLL_SECONDS` that is not a number stops `hub next` with a
/// message that names the variable, so the hub knows what to fix.
#[test]
fn next_refuses_poll_seconds_not_a_number() {
    let test_tools = TestTools::new();
    let mut invocation = make_invocation(&test_tools);
    invocation.poll_seconds = Some(OsString::from("soon"));
    let run = test_tools.run_path();

    let next = run_hub(&invocation, &["next", "--run", run.to_str().unwrap()]);

    let Err(HubError::Usage(message)) = next else {
        panic!("{next:?}");
    };
    assert_eq!(message, "HUB_POLL_SECONDS is soon, not a number of seconds");
}

/// A message held for a running worker that is parked before it goes out
/// must reopen the worker, then reach it once it starts. Without this,
/// a send that races a park leaves the message held forever.
#[test]
fn run_next_reopens_session_with_held_message() {
    let mut test_tools = TestTools::new();
    // Hold a message while the user is in the worker's pane.
    test_tools.herdr.agents = vec![Agent {
        focused: true,
        ..make_agent(WORKER, AgentStatus::Idle)
    }];
    send_to_worker(&test_tools, "Review comments are in.").unwrap();
    // Park the worker before the message goes out.
    test_tools.herdr.agents.clear();
    park_worker(&mut test_tools, "ses_007");

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "timeout (hub -)");
    assert_eq!(second, "timeout (hub -)");
    assert_eq!(test_tools.herdr.started.borrow().len(), 1);
    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [(WORKER.to_owned(), "hub: Review comments are in.".to_owned())]
    );
}

/// A held message whose parked session cannot reopen must reach the
/// hub as `not sent`, once. Kept held, it would be tried on every
/// check and never sent, and nothing would tell the hub.
#[test]
fn run_next_prints_failed_reopen_once() {
    let mut test_tools = TestTools::new();
    // Hold a message while the user is in the worker's pane.
    test_tools.herdr.agents = vec![Agent {
        focused: true,
        ..make_agent(WORKER, AgentStatus::Idle)
    }];
    send_to_worker(&test_tools, "Review comments are in.").unwrap();
    // Park the worker, then lose its session from the database.
    test_tools.herdr.agents.clear();
    park_worker(&mut test_tools, "ses_007");
    fs::remove_file(test_tools.build_opencode_path()).unwrap();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(
        first,
        "not sent demo-kb-007-impl: the session is not in the database (hub -)"
    );
    assert_eq!(second, "timeout (hub -)");
    assert!(test_tools.herdr.started.borrow().is_empty());
}

/// Noon on a day long past, so a message for 20:00 that day is due.
const PAST_NOON: &str = "2020-01-01T12:00:00+00:00[UTC]";

/// Noon on a day far ahead, so a message for 20:00 that day waits.
const FUTURE_NOON: &str = "2099-01-01T12:00:00+00:00[UTC]";

/// Stores `text` from `/tmp/resume.md` for 20:00 on the day of `now`.
fn store_for_eight_pm(test_tools: &TestTools, now: &str, to: Recipients, text: &str) {
    let request = AtRequest {
        time: "20:00".parse().unwrap(),
        to,
        file: PathBuf::from("/tmp/resume.md"),
        text: text.to_owned(),
    };
    run_at(&test_tools.run(), request, &make_time(now)).unwrap();
}

/// A message must go out once its time comes, and only then. Sent
/// early, it ends a rule before its time. Sent on every check, it
/// interrupts the session every 5 seconds. The hub must see the timed
/// line once, in the check that sent it, or it never learns the
/// message went out.
#[test]
fn run_next_sends_and_announces_due_message() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    store_for_eight_pm(
        &test_tools,
        PAST_NOON,
        make_docs_fix_recipients(),
        "Resume work.",
    );
    store_for_eight_pm(
        &test_tools,
        FUTURE_NOON,
        make_docs_fix_recipients(),
        "Stop for the night.",
    );

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "timed message to 1 session: /tmp/resume.md (hub -)");
    assert_eq!(second, "timeout (hub -)");
    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [("docs-fix".to_owned(), "hub: Resume work.".to_owned())]
    );
}

/// `--all` must reach only workers, a session on a card or one that
/// has reported. A hub may act on a worker's message, such as one to
/// stop for the night, and stop its own sessions. The user's own chat
/// would get an order meant for workers.
#[test]
fn run_next_limits_timed_all_to_workers() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-3", AgentStatus::Idle),
        make_agent("demo-kb-007-impl", AgentStatus::Idle),
        make_agent("docs-fix", AgentStatus::Idle),
        make_agent("notes-chat", AgentStatus::Idle),
        // A name with a card shape whose key `card list` lacks, so this
        // is the user's own session, not a worker.
        make_agent("merge-553-fix", AgentStatus::Idle),
    ];
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    // A hub can report to the hub that started it, so a report alone
    // does not make a worker.
    for name in ["kanban-hub-3", "docs-fix"] {
        let read_report = test_tools
            .run_path()
            .join(format!("report-{name}.1200.read"));
        fs::write(read_report, "Plan ready.\n").unwrap();
    }
    store_for_eight_pm(
        &test_tools,
        PAST_NOON,
        Recipients::AllWorkers,
        "Resume work.",
    );

    check_once(&test_tools);

    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [
            (
                "demo-kb-007-impl".to_owned(),
                "hub: Resume work.".to_owned()
            ),
            ("docs-fix".to_owned(), "hub: Resume work.".to_owned()),
        ]
    );
}

/// A timed message to every running worker waits for a check where
/// `card list` works. On a failing list the hub cannot tell workers
/// from the user's own sessions, so the message must stay stored.
/// Sent early it would reach the wrong sessions, and dropped it would
/// be lost.
#[test]
fn run_next_holds_message_when_list_fails() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("demo-kb-007-impl", AgentStatus::Idle)];
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    store_for_eight_pm(
        &test_tools,
        PAST_NOON,
        Recipients::AllWorkers,
        "Resume work.",
    );
    let timed = test_tools.run_path().join("timed");

    // The list fails, so this check holds the message and sends none.
    test_tools.cards.read_error = Some("card: no default vault".to_owned());
    let first = check_once(&test_tools);

    assert_eq!(first, "timeout (hub -)");
    assert_eq!(fs::read_dir(&timed).unwrap().count(), 1);
    assert!(test_tools.herdr.prompts.borrow().is_empty());

    // The next check, with the list working, sends the held message.
    test_tools.cards.read_error = None;
    let second = check_once(&test_tools);

    assert_eq!(second, "timed message to 1 session: /tmp/resume.md (hub -)");
    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [(
            "demo-kb-007-impl".to_owned(),
            "hub: Resume work.".to_owned()
        )]
    );
    assert_eq!(fs::read_dir(&timed).unwrap().count(), 0);
}

/// A send problem wins the line of the check that held the message.
/// The timed line must still print once in a later check, or the hub
/// never learns that the message went out.
#[test]
fn run_next_prints_timed_line_after_failure() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    let to = Recipients::Names(vec!["docs-fix".to_owned(), "gone-fix".to_owned()]);
    store_for_eight_pm(&test_tools, PAST_NOON, to, "Resume work.");

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);
    let third = check_once(&test_tools);

    assert_eq!(first, "not sent gone-fix: the session is gone (hub -)");
    assert_eq!(
        second,
        "timed message to 2 sessions: /tmp/resume.md (hub -)"
    );
    assert_eq!(third, "timeout (hub -)");
}

/// A message held for a blocked session must go out once it frees,
/// exactly once. Held forever, the worker never hears it; sent on every
/// check, the worker does the work again each time.
#[test]
fn run_next_sends_held_message_once_free() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];
    let held = send(
        &test_tools.tools(),
        &test_tools,
        "docs-fix",
        "Rebase on main.",
    )
    .unwrap();
    check_once(&test_tools);
    let prompts_while_blocked = test_tools.herdr.prompts.borrow().len();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];

    check_once(&test_tools);
    check_once(&test_tools);

    assert_eq!(held.lines, ["held docs-fix: it is blocked"]);
    assert_eq!(prompts_while_blocked, 0);
    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [("docs-fix".to_owned(), "hub: Rebase on main.".to_owned())]
    );
    assert_eq!(
        list_send_files(&test_tools.run_path()),
        Vec::<String>::new()
    );
}

/// Messages held for one session go out in the order they were sent,
/// even in the same second. A newer answer arriving first
/// confuses the worker.
#[test]
fn run_next_sends_held_messages_oldest_first() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];
    for text in ["First.", "Second.", "Third."] {
        send(&test_tools.tools(), &test_tools, "docs-fix", text).unwrap();
    }
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];

    check_once(&test_tools);
    check_once(&test_tools);
    check_once(&test_tools);

    let texts: Vec<String> = test_tools
        .herdr
        .prompts
        .borrow()
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert_eq!(texts, ["hub: First.", "hub: Second.", "hub: Third."]);
}

/// A first message can make a worker ask for permission a moment after
/// Herdr shows it working. Text typed into that permission prompt
/// answers it, so the next message must wait for a later check.
#[test]
fn run_next_holds_message_until_later_check() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];
    send(&test_tools.tools(), &test_tools, "docs-fix", "First.").unwrap();
    send(&test_tools.tools(), &test_tools, "docs-fix", "Second.").unwrap();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    test_tools.herdr.after_prompt = vec![make_agent("docs-fix", AgentStatus::Working)];

    check_once(&test_tools);

    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [("docs-fix".to_owned(), "hub: First.".to_owned())]
    );
    assert_eq!(
        list_send_files(&test_tools.run_path()),
        ["docs-fix.20261111-221400.2.held"]
    );
}

/// Each prompt in a check can take up to a minute, and the user may
/// enter another session's pane meanwhile. That session's message must
/// wait, or its text lands in the middle of what the user is typing.
#[test]
fn run_next_holds_message_focused_during_check() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("docs-fix", AgentStatus::Blocked),
        make_agent("notes-fix", AgentStatus::Blocked),
    ];
    send(&test_tools.tools(), &test_tools, "docs-fix", "First.").unwrap();
    send(&test_tools.tools(), &test_tools, "notes-fix", "Second.").unwrap();
    test_tools.herdr.agents = vec![
        make_agent("docs-fix", AgentStatus::Idle),
        make_agent("notes-fix", AgentStatus::Idle),
    ];
    test_tools.herdr.after_prompt = vec![Agent {
        focused: true,
        ..make_agent("notes-fix", AgentStatus::Idle)
    }];

    check_once(&test_tools);

    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [("docs-fix".to_owned(), "hub: First.".to_owned())]
    );
    assert_eq!(
        list_send_files(&test_tools.run_path()),
        ["notes-fix.20261111-221400.1.held"]
    );
}

/// A worker that hands off on its card leaves a new session on the same
/// card. A message held for the old name must reach the newest session
/// on the card. Left behind, it is lost with the old session, and sent
/// to an older session still open there, it reaches the wrong worker.
#[test]
fn run_next_moves_message_to_card_successor() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("demo-kb-012-impl", AgentStatus::Blocked)];
    send(
        &test_tools.tools(),
        &test_tools,
        "demo-kb-012-impl",
        "Rebase on main.",
    )
    .unwrap();
    test_tools.herdr.agents = vec![
        Agent {
            session_id: Some("ses_plan".to_owned()),
            ..make_agent("demo-kb-012-plan", AgentStatus::Idle)
        },
        Agent {
            session_id: Some("ses_new".to_owned()),
            ..make_agent("demo-kb-012-fix", AgentStatus::Idle)
        },
    ];
    test_tools.cards.card_notes = [(
        "DEMO-KB-012".to_owned(),
        CardNote {
            sessions: vec![
                "ses_plan".to_owned(),
                "ses_old".to_owned(),
                "ses_new".to_owned(),
            ],
            ..CardNote::default()
        },
    )]
    .into();

    check_once(&test_tools);
    check_once(&test_tools);

    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [(
            "demo-kb-012-fix".to_owned(),
            "hub: Rebase on main.".to_owned()
        )]
    );
    let events = read_events(&test_tools.run_path());
    let moved = events
        .iter()
        .find(|event| event["event"] == "moved")
        .unwrap();
    assert_eq!(moved["name"], "demo-kb-012-impl");
    assert_eq!(moved["to"], "demo-kb-012-fix");
}

/// Two processes may reach the same held message, such as `hub next`
/// and a worker's `hub inbox`. Only the one whose claim succeeds may
/// send it; the other must leave it alone, or the worker gets it twice.
#[test]
fn run_next_skips_message_claimed_elsewhere() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("docs-fix", AgentStatus::Blocked),
        make_agent("notes-fix", AgentStatus::Blocked),
    ];
    send(&test_tools.tools(), &test_tools, "docs-fix", "First.").unwrap();
    send(&test_tools.tools(), &test_tools, "notes-fix", "Second.").unwrap();
    let sends = test_tools.run_path().join("sends");
    // While the first session's prompt runs, another process claims
    // the second session's message.
    test_tools.herdr.on_prompt = Some(Box::new(move || {
        let held = sends.join("notes-fix.20261111-221400.1.held");
        let _ = fs::rename(&held, held.with_extension("sending"));
    }));
    test_tools.herdr.agents = vec![
        make_agent("docs-fix", AgentStatus::Idle),
        make_agent("notes-fix", AgentStatus::Idle),
    ];

    check_once(&test_tools);

    assert_eq!(
        *test_tools.herdr.prompts.borrow(),
        [("docs-fix".to_owned(), "hub: First.".to_owned())]
    );
    assert_eq!(
        list_send_files(&test_tools.run_path()),
        ["notes-fix.20261111-221400.1.sending"]
    );
}

/// A message sent with `--machine laptop` must go through that
/// machine's Herdr when `hub next` sends it later. Sent through this
/// machine's Herdr, it reaches a different session or none.
#[test]
fn run_next_sends_through_message_machine() {
    let mut test_tools = TestTools::new();
    let laptop = InMemoryHerdr {
        agents: vec![make_agent("docs-fix", AgentStatus::Blocked)],
        ..InMemoryHerdr::default()
    };
    let request = SendRequest {
        name: "docs-fix".parse().unwrap(),
        machine: Some("laptop".to_owned()),
        text: "Rebase on main.".to_owned(),
    };
    let laptop_tools = Tools {
        herdr: &laptop,
        ..test_tools.tools()
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_send(&laptop_tools, &test_tools.run(), &request, &now).unwrap();
    let laptop = InMemoryHerdr {
        agents: vec![make_agent("docs-fix", AgentStatus::Idle)],
        ..InMemoryHerdr::default()
    };
    test_tools.herdr.machines = [("laptop".to_owned(), laptop)].into();

    check_once(&test_tools);

    assert_eq!(test_tools.herdr.prompts.borrow().len(), 0);
    assert_eq!(
        *test_tools.herdr.machines["laptop"].prompts.borrow(),
        [("docs-fix".to_owned(), "hub: Rebase on main.".to_owned())]
    );
}

/// A saved machine whose Herdr cannot be reached, such as a laptop
/// that is asleep, says nothing about its sessions. Its messages must
/// stay held for a later check, not become not sent as if the session
/// were gone.
#[test]
fn run_next_holds_message_of_unreachable_machine() {
    let mut test_tools = TestTools::new();
    let laptop = InMemoryHerdr {
        agents: vec![make_agent("docs-fix", AgentStatus::Blocked)],
        ..InMemoryHerdr::default()
    };
    let request = SendRequest {
        name: "docs-fix".parse().unwrap(),
        machine: Some("laptop".to_owned()),
        text: "Rebase on main.".to_owned(),
    };
    let laptop_tools = Tools {
        herdr: &laptop,
        ..test_tools.tools()
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_send(&laptop_tools, &test_tools.run(), &request, &now).unwrap();
    let laptop = InMemoryHerdr::default();
    laptop.fail_next(
        "list_agents",
        make_refusal(HerdrCode::Other("server_unavailable".to_owned())),
    );
    test_tools.herdr.machines = [("laptop".to_owned(), laptop)].into();

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub -)");
    assert_eq!(
        list_send_files(&test_tools.run_path()),
        ["docs-fix.20261111-221400.1.held"]
    );
}

/// A held message whose session is gone, with no new session on its
/// card, must reach the hub as `not sent` with its text kept. Each one
/// needs its own line, since the hub hears of it only once.
#[test]
fn run_next_prints_each_not_sent_message() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("docs-fix", AgentStatus::Blocked),
        make_agent("notes-fix", AgentStatus::Blocked),
    ];
    send(&test_tools.tools(), &test_tools, "docs-fix", "First.").unwrap();
    send(&test_tools.tools(), &test_tools, "notes-fix", "Second.").unwrap();
    test_tools.herdr.agents = Vec::new();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);
    let third = check_once(&test_tools);

    assert_eq!(first, "not sent docs-fix: the session is gone (hub -)");
    assert_eq!(second, "not sent notes-fix: the session is gone (hub -)");
    assert_eq!(third, "timeout (hub -)");
    let run_path = test_tools.run_path();
    assert_eq!(
        list_send_files(&run_path),
        [
            "docs-fix.20261111-221400.1.notsent",
            "notes-fix.20261111-221400.1.notsent",
        ]
    );
    let message = read_send_file(&run_path, "docs-fix.20261111-221400.1.notsent");
    assert_eq!(message["text"], "First.");
    assert_eq!(message["reason"], "the session is gone");
}

/// When Herdr fails on a held message, `hub next` must print it, since
/// nothing prints it again. A refusal keeps the text as not sent with
/// its reason. A timeout keeps it as sending, since it may have arrived.
#[test]
fn run_next_prints_failed_held_message() {
    struct Case {
        name: &'static str,
        code: HerdrCode,
        line: &'static str,
        file: &'static str,
        reason: Option<&'static str>,
    }
    let cases = [
        Case {
            name: "not-sent",
            code: HerdrCode::Other("agent_blocked".to_owned()),
            line: "not sent docs-fix: Herdr said no (hub -)",
            file: "docs-fix.20261111-221400.1.notsent",
            reason: Some("Herdr said no"),
        },
        Case {
            name: "unsure",
            code: HerdrCode::Timeout,
            line: "unsure docs-fix: Herdr said no (hub -)",
            file: "docs-fix.20261111-221400.1.sending",
            reason: None,
        },
    ];

    for case in cases {
        let mut test_tools = TestTools::new();
        test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];
        send(
            &test_tools.tools(),
            &test_tools,
            "docs-fix",
            "Rebase on main.",
        )
        .unwrap();
        test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
        test_tools
            .herdr
            .fail_next("prompt", make_refusal(case.code));

        let line = check_once(&test_tools);

        assert_eq!(line, case.line, "{}", case.name);
        let run_path = test_tools.run_path();
        assert_eq!(list_send_files(&run_path), [case.file], "{}", case.name);
        let message = read_send_file(&run_path, case.file);
        assert_eq!(message["text"], "Rebase on main.", "{}", case.name);
        assert_eq!(message["reason"].as_str(), case.reason, "{}", case.name);
    }
}

/// A hub restarts `hub next` after every line, and a restart must take
/// over from any older `hub next` still waiting. An older one that
/// keeps running holds the watcher lock, so the new one never checks
/// and the hub misses every report.
#[test]
fn hub_next_newer_watcher_replaces_older() {
    let folder = TempFolder::new();
    folder.write_script(
        "herdr",
        r#"{"result":{"agents":[],"workspaces":[]}}"#,
        "",
        0,
    );
    let run = folder.path().join("run");
    fs::create_dir(&run).unwrap();
    // The children get only these variables, so the user's own Herdr
    // is never reached.
    let start_next = |timeout: &str| {
        Command::new(env!("CARGO_BIN_EXE_hub"))
            .args(["next", "--timeout", timeout])
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
            .env("HOME", folder.path())
            .env("HUB_RUN", &run)
            .env("HUB_POLL_SECONDS", "0.1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };

    // Start the first watcher and wait until it has claimed the run
    // folder; its timeout only ends the test if nothing replaces it.
    let older = start_next("20");
    let claim = run.join(".watcher-pid");
    let started = Instant::now();
    while fs::read_to_string(&claim).unwrap_or_default().trim() != older.id().to_string() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "older never claimed"
        );
        thread::sleep(Duration::from_millis(20));
    }
    // Start the second, which runs one check once it has the lock.
    let newer = start_next("0");
    let older = older.wait_with_output().unwrap();
    let newer = newer.wait_with_output().unwrap();

    assert_eq!(
        String::from_utf8_lossy(&older.stdout),
        "replaced by a newer hub next\n"
    );
    assert!(older.status.success());
    assert_eq!(String::from_utf8_lossy(&newer.stdout), "timeout (hub -)\n");
    assert!(newer.status.success());
}

/// Runs one `run_next` check and returns its line.
fn check_once(test_tools: &TestTools) -> String {
    run_one_check(test_tools, false)
}

/// Runs one `run_next` check that also starts reviews, and returns
/// its line.
fn check_once_starting_reviews(test_tools: &TestTools) -> String {
    run_one_check(test_tools, true)
}

/// Runs one check, with `--start-reviews` when `start_reviews` is set.
fn run_one_check(test_tools: &TestTools, start_reviews: bool) -> String {
    let options = NextOptions {
        timeout: Some(Duration::ZERO),
        poll: Duration::ZERO,
        json: false,
        process_id: 1,
        cwd: test_tools.path().to_owned(),
        start_reviews,
    };
    let outcome = run_next(&test_tools.tools(), &test_tools.run(), &options).unwrap();
    outcome.lines.join("\n")
}

/// Writes `report-NAME.md` with a modification time a minute ago, old
/// enough for `run_next` to announce it.
fn write_old_report(test_tools: &TestTools, name: &str) {
    let path = test_tools.run_path().join(format!("report-{name}.md"));
    fs::write(&path, "PR opened.\n").unwrap();
    let a_minute_ago = SystemTime::now() - Duration::from_secs(60);
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(a_minute_ago)
        .unwrap();
}

/// Deletes `.minute-pass.json`, so the next check runs the minute pass
/// at once instead of a minute later.
fn forget_minute_pass(test_tools: &TestTools) {
    fs::remove_file(test_tools.run_path().join(".minute-pass.json")).unwrap();
}

/// Adds an idle worker whose report was read, on a card at `stage`,
/// working from a folder outside any repository, so git finds nothing
/// unsaved.
fn add_finished_worker(test_tools: &mut TestTools, name: &str, key: &str, stage: Stage) {
    let folder = test_tools.path().to_owned();
    test_tools.herdr.agents.push(Agent {
        session_id: Some(format!("ses_{name}")),
        folders: vec![folder],
        ..make_agent(name, AgentStatus::Idle)
    });
    test_tools.cards.stages.insert(key.to_owned(), stage);
    test_tools
        .cards
        .card_notes
        .insert(key.to_owned(), CardNote::default());
    let archive = format!("report-{name}.2214.read");
    fs::write(test_tools.run_path().join(archive), "PR opened.\n").unwrap();
}

/// Makes the hub's own pane `w1:kanban-hub` hold session `ses_hub`,
/// whose last step read `tokens` of context.
fn set_hub_context(test_tools: &mut TestTools, tokens: u64) {
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_hub".to_owned()),
        ..make_agent("kanban-hub", AgentStatus::Working)
    });
    test_tools.own_pane = Some("w1:kanban-hub".to_owned());
    let step = OpenCodeRow {
        session: "ses_hub",
        kind: "assistant",
        updated_ms: 0,
        data: json!({"tokens": {"input": tokens, "cache": {"read": 0, "write": 0}}}),
    };
    write_opencode_db(&test_tools.build_opencode_path(), &[step]);
}

/// Makes this hub `kanban-hub-2`, in pane `w1:kanban-hub-2`, with a
/// `rules.md` model at medium effort and a `handoff` event from the old
/// hub `kanban-hub-1` whose review is due. Returns the review file.
fn add_due_review(test_tools: &mut TestTools) -> PathBuf {
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-2", AgentStatus::Working));
    test_tools.own_pane = Some("w1:kanban-hub-2".to_owned());
    let run_path = test_tools.run_path();
    let model_rule = "- start hubs with `--model 'claude-code/claude-opus-5-5#medium'`.";
    fs::write(run_path.join("rules.md"), format!("{model_rule}\n")).unwrap();
    approve_rules(&run_path, &[model_rule]);
    let review = test_tools
        .state_folder()
        .join("handoffs/20261111-kanban-hub-1-review.md");
    let handoff = json!({
        "at": "2026-11-11T22:14:00Z",
        "event": "handoff",
        "old": "kanban-hub-1",
        "old_session": "ses_kanban-hub-1",
        "tab": "w1:t-kanban-hub-1",
        "new": "kanban-hub-2",
        "review": review,
    });
    fs::write(run_path.join("events.jsonl"), format!("{handoff}\n")).unwrap();
    review
}

/// The hub runs `run_read` and a new `run_next` in one reply, so a
/// report line must be recorded when it prints. Wiring that prints it
/// but never records it wakes the hub for the same report on every
/// restart.
#[test]
fn run_next_records_report_it_prints() {
    let test_tools = TestTools::new();
    write_old_report(&test_tools, "docs-fix");

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "report docs-fix (hub -)");
    assert_eq!(second, "timeout (hub -)");
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "announced");
    assert_eq!(events[0]["name"], "docs-fix");
}

/// A report the watch found missed tells the hub that no `run_next`
/// ran for 10 minutes. It prints once as `missed report`, in place of
/// the plain report line, and counts as announced, so the hub is not
/// woken twice for it.
#[test]
fn run_next_prints_missed_report_once() {
    let test_tools = TestTools::new();
    write_old_report(&test_tools, "docs-fix");
    let report = test_tools.run_path().join("report-docs-fix.md");
    let modified = fs::metadata(&report).unwrap().modified().unwrap();
    let mtime_ns = modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let missed = json!({"at": "2026-11-12T08:12:00Z", "event": "report_missed",
        "name": "docs-fix", "mtime_ns": u64::try_from(mtime_ns).unwrap()});
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{missed}\n"),
    )
    .unwrap();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "missed report docs-fix (hub -)");
    assert_eq!(second, "timeout (hub -)");
}

/// A worker that stays idle after the watch's one prod still owes its
/// report, and only the hub can decide what to do. It hears of the
/// prod once, since a line at every check would wake it every 5
/// seconds.
#[test]
fn run_next_prints_unanswered_prod_once() {
    let test_tools = TestTools::new();
    let unanswered = json!({"at": "2026-11-12T08:30:00Z", "event": "prod_unanswered",
        "name": "docs-fix", "since": "2026-11-12T08:00:00Z"});
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{unanswered}\n"),
    )
    .unwrap();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "no report from docs-fix after a prod (hub -)");
    assert_eq!(second, "timeout (hub -)");
}

/// A wakeup a scan handed over tells the hub of a change it would
/// otherwise have to look for. Each kind prints its line once, since a
/// line at every restart of `hub next` would wake the hub again for one
/// change.
#[test]
fn run_next_prints_wakeup_once() {
    let cases = [
        (
            "failed-check",
            json!({"kind": "pr_check_failed", "card": "DEMO-12", "repo": "demo/app", "pr": 498}),
            "pr check failed DEMO-12 PR #498 (hub -)",
        ),
        (
            "finished-request",
            json!({"kind": "request_finished", "ref_id": "A0016cd", "state": "declined",
                "summary": "merge #20, demo/app"}),
            "request finished A0016cd declined: merge #20, demo/app (hub -)",
        ),
        (
            "freed-slot",
            json!({"kind": "capacity_available", "active": 2, "limit": 3, "ready_todo": 4}),
            "capacity available: 2 of 3 active, 4 ready (hub -)",
        ),
    ];

    for (case_name, wakeup, line) in cases {
        let test_tools = TestTools::new();
        let handed = json!({"at": "2026-11-12T08:30:00Z", "event": "wakeup_handed",
            "id": format!("{case_name}:1"), "wakeup": wakeup});
        fs::write(
            test_tools.run_path().join("events.jsonl"),
            format!("{handed}\n"),
        )
        .unwrap();

        let first = check_once(&test_tools);
        let second = check_once(&test_tools);

        assert_eq!(first, line, "{case_name}");
        assert_eq!(second, "timeout (hub -)", "{case_name}");
    }
}

/// A hub acts on the rebase line alone, so the line must name the
/// card and say how its branch stands. A conflict printed as `behind`
/// would have the hub expect a rebase that needs no hand edits.
#[test]
fn run_next_prints_rebase_line() {
    let test_tools = TestTools::new();
    // A scan hands each rebase with the state it read and the base's
    // commit.
    let make_handed = |card: &str, state: Value| {
        json!({"at": "2026-11-12T08:30:00Z", "event": "wakeup_handed",
            "id": format!("rebase-needed:{card}:0a1b2c3"),
            "wakeup": {"kind": "rebase_needed", "card": card, "state": state,
                "base_commit": "0a1b2c3"}})
    };
    let behind = make_handed("DEMO-12", json!({"clean_behind": {"commits": 3}}));
    let conflict = make_handed(
        "DEMO-13",
        json!({"text_conflict": {"files": ["a.rs", "b.rs"]}}),
    );
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{behind}\n{conflict}\n"),
    )
    .unwrap();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "rebase needed DEMO-12: behind by 3 (hub -)");
    assert_eq!(second, "rebase needed DEMO-13: conflict (2 files) (hub -)");
}

/// A worker that ignores a second prod, for a later report it owes,
/// must wake the hub again. Otherwise the hub never learns that the
/// worker sat idle a second time.
#[test]
fn run_next_prints_later_prod_again() {
    let test_tools = TestTools::new();
    let events = test_tools.run_path().join("events.jsonl");
    let earlier = json!({"at": "2026-11-12T08:30:00Z", "event": "prod_unanswered",
        "name": "docs-fix", "since": "2026-11-12T08:00:00Z"});
    fs::write(&events, format!("{earlier}\n")).unwrap();
    // The hub hears of the first prod here.
    check_once(&test_tools);
    let later = json!({"at": "2026-11-12T09:30:00Z", "event": "prod_unanswered",
        "name": "docs-fix", "since": "2026-11-12T09:00:00Z"});
    fs::write(&events, format!("{earlier}\n{later}\n")).unwrap();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "no report from docs-fix after a prod (hub -)");
    assert_eq!(second, "timeout (hub -)");
}

/// A worker that reports after the watch logged its unanswered prod
/// has answered it. Telling the hub "no report" then would be false
/// and could make it chase a worker that already finished.
#[test]
fn run_next_skips_prod_answered_by_report() {
    let test_tools = TestTools::new();
    let unanswered = json!({"at": "2026-11-12T08:30:00Z", "event": "prod_unanswered",
        "name": "docs-fix", "since": "2026-11-12T08:00:00Z"});
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{unanswered}\n"),
    )
    .unwrap();
    write_old_report(&test_tools, "docs-fix");

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "report docs-fix (hub -)");
    assert_eq!(second, "timeout (hub -)");
}

/// A report from before the owed time does not answer the prod. A
/// worker that reported, got new work and then ignored the prod still
/// owes a report, and the hub must hear of it.
#[test]
fn run_next_prints_prod_after_older_report() {
    let test_tools = TestTools::new();
    write_old_report(&test_tools, "docs-fix");
    // The hub has read the old report, so only the prod is news.
    fs::rename(
        test_tools.run_path().join("report-docs-fix.md"),
        test_tools.run_path().join("report-docs-fix.0750.read"),
    )
    .unwrap();
    let since = jiff::Timestamp::now();
    let unanswered = json!({"at": since.to_string(), "event": "prod_unanswered",
        "name": "docs-fix", "since": since.to_string()});
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{unanswered}\n"),
    )
    .unwrap();

    let first = check_once(&test_tools);

    assert_eq!(first, "no report from docs-fix after a prod (hub -)");
}

/// A session that stays blocked must wake the hub once, not every 5
/// seconds, and must wake it again when it blocks a second time.
#[test]
fn run_next_prints_each_blocked_state_once() {
    let mut test_tools = TestTools::new();
    let make_blocked_agent = |state_seq| Agent {
        state_seq,
        ..make_agent("demo-kb-009-auto", AgentStatus::Blocked)
    };
    test_tools.herdr.agents = vec![make_blocked_agent(4)];

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);
    test_tools.herdr.agents = vec![make_blocked_agent(6)];
    let third = check_once(&test_tools);

    assert_eq!(first, "blocked demo-kb-009-auto (hub -)");
    assert_eq!(second, "timeout (hub -)");
    assert_eq!(third, "blocked demo-kb-009-auto (hub -)");
}

/// The hub must hear "hand off now" once it reaches 150k, and only
/// once, or it either runs out of context or is told on every wake.
#[test]
fn run_next_tells_hub_hand_off_once() {
    let mut test_tools = TestTools::new();
    set_hub_context(&mut test_tools, 150_000);

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "hand off now: hub at 150k");
    assert_eq!(second, "timeout (hub 150k)");
}

/// A Pi hub must hear "hand off now" at 150k, and only once, so its
/// saved `hub_context_told` line must read back as the same Pi session.
/// The count includes the reply's output, which joins the next request,
/// so this hub is at the mark only with its 10 output tokens.
#[test]
fn run_next_tells_pi_hub_handoff_once() {
    let mut test_tools = TestTools::new();
    let session = test_tools.path().join("pi-hub.jsonl");
    let reply = r#"{"type":"message","id":"a1","parentId":null,"message":{"role":"assistant","usage":{"input":9990,"output":10,"cacheRead":130000,"cacheWrite":10000},"stopReason":"stop"}}"#;
    fs::write(&session, format!("{reply}\n")).unwrap();
    test_tools.herdr.agents.push(Agent {
        kind: AgentKind::Pi,
        session_id: Some(session.display().to_string()),
        ..make_agent("kanban-hub", AgentStatus::Working)
    });
    test_tools.own_pane = Some("w1:kanban-hub".to_owned());

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "hand off now: hub at 150k");
    assert_eq!(second, "timeout (hub 150k)");
}

/// A hub told to hand off before `hub` saved programs has a
/// `hub_context_told` line with no program. It must still count for
/// that OpenCode hub, or every hub past 150k is told again after an
/// update.
#[test]
fn run_next_honors_told_line_without_program() {
    let mut test_tools = TestTools::new();
    set_hub_context(&mut test_tools, 150_000);
    let told = r#"{"at":"2026-11-11T22:00:00Z","event":"hub_context_told","session":"ses_hub"}"#;
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{told}\n"),
    )
    .unwrap();

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub 150k)");
}

/// The `hub_context_told` line saves the hub's program beside its
/// session, so a later `hub` reads a Pi hub's line without guessing
/// from the ID.
#[test]
fn run_next_saves_program_with_told_session() {
    let mut test_tools = TestTools::new();
    set_hub_context(&mut test_tools, 150_000);

    check_once(&test_tools);

    let events = read_events(&test_tools.run_path());
    let told = events
        .iter()
        .find(|event| event["event"] == "hub_context_told")
        .unwrap();
    assert_eq!(told["session"], "ses_hub");
    assert_eq!(told["program"], "opencode");
}

/// `.recorded-hub.json` saves the hub's program beside its session, so
/// a later `hub` finds a Pi hub's record without guessing from the ID.
#[test]
fn run_next_records_hub_program() {
    let mut test_tools = TestTools::new();
    test_tools.own_session = Some(make_opencode_session("ses_hub"));

    check_once(&test_tools);

    let path = test_tools.run_path().join(".recorded-hub.json");
    let record: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(record["session_id"], "ses_hub");
    assert_eq!(record["program"], "opencode");
}

/// Herdr can drop the hub pane's name after the hub's OpenCode
/// restarts. The hub must still be told to hand off, and told how to
/// name its pane again, or it runs out of context with no warning.
#[test]
fn run_next_hands_off_unnamed_hub_pane() {
    let mut test_tools = TestTools::new();
    set_hub_context(&mut test_tools, 150_000);
    test_tools.herdr.agents[0].name = String::new();

    let line = check_once(&test_tools);

    assert_eq!(
        line,
        "hand off now: hub at 150k\n\
         hub pane has no name -> herdr agent rename w1:kanban-hub NAME"
    );
}

/// A crash can cut the log's last line short, and a newer hub can
/// write events this one does not know. Either must be skipped while
/// the lines after it still count, or `run_next` stops for the rest of
/// the run or announces a report again.
#[test]
fn run_next_reads_log_past_broken_lines() {
    let test_tools = TestTools::new();
    write_old_report(&test_tools, "docs-fix");
    check_once(&test_tools);
    let run_path = test_tools.run_path();
    let announced = fs::read_to_string(run_path.join("events.jsonl")).unwrap();
    let unknown = r#"{"at":"2026-11-11T03:14:03Z","event":"newer_kind","name":"docs-fix"}"#;
    let cut_off = r#"{"at":"2026-11-11T03:14:05Z","event":"anno"#;
    fs::write(
        run_path.join("events.jsonl"),
        format!("{unknown}\n{announced}{cut_off}"),
    )
    .unwrap();

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub -)");
}

/// A newer `run_next` can take over while an older one is still in its
/// check. The older one must then record nothing, or the newer one
/// never prints that report and the hub never reads it.
#[test]
fn run_next_records_nothing_once_superseded() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];
    let request = SendRequest {
        name: "docs-fix".parse().unwrap(),
        machine: None,
        text: "Rebase on main.".to_owned(),
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_send(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    write_old_report(&test_tools, "notes-fix");
    // A newer watcher claims the run folder while the held message is
    // typed.
    let claim = test_tools.run_path().join(".watcher-pid");
    test_tools.herdr.on_prompt = Some(Box::new(move || fs::write(&claim, "2\n").unwrap()));

    let replaced = check_once(&test_tools);
    let next_check = check_once(&test_tools);

    assert_eq!(replaced, "replaced by a newer hub next");
    assert_eq!(next_check, "report notes-fix (hub -)");
}

/// The hub must hear once when the `card board` counts go over their
/// limit, so it starts no new work, and again after they fell back and
/// rose again. Telling it on every check costs a hub turn each time,
/// and never telling it again lets the cards pile up a second time.
/// Counts already over their limit when the run starts are not a
/// crossing, so the first check stays quiet.
#[test]
fn run_next_wakes_once_per_board_crossing() {
    let mut test_tools = TestTools::new();
    // The review count alone passes its limit; a combined count once
    // hid this.
    let make_board_counts = |in_review| CardBoardCounts {
        active: 2,
        in_review,
        active_limit: 8,
        in_review_limit: 6,
    };
    test_tools.cards.board = Some(make_board_counts(9));

    let first = check_once(&test_tools);
    forget_minute_pass(&test_tools);
    let still_over = check_once(&test_tools);
    test_tools.cards.board = Some(make_board_counts(6));
    forget_minute_pass(&test_tools);
    let under = check_once(&test_tools);
    test_tools.cards.board = Some(make_board_counts(9));
    forget_minute_pass(&test_tools);
    let over_again = check_once(&test_tools);

    assert_eq!(first, "timeout (hub -)");
    assert_eq!(still_over, "timeout (hub -)");
    assert_eq!(under, "timeout (hub -)");
    assert_eq!(
        over_again,
        "board over its limit: active 2 of 8, in-review 9 of 6 (hub -)"
    );
}

/// The hub must hear once that a merge left a card open, with what
/// holds it, so it ticks what was checked or asks the user. Silence
/// leaves the card for the user to close by hand, and a line on every
/// check costs a hub turn each time. A later reason must print again,
/// since the card is still open.
#[test]
fn run_next_prints_each_merge_wait_once() {
    let mut test_tools = TestTools::new();
    let key = "DEMO-KB-007".to_owned();
    test_tools.cards.stages.insert(key.clone(), Stage::Active);
    let two_unticked = "2 unticked in Acceptance Criteria".to_owned();
    test_tools
        .cards
        .merge_waits
        .insert(key.clone(), two_unticked);

    let first = check_once(&test_tools);
    forget_minute_pass(&test_tools);
    let same_reason = check_once(&test_tools);
    let one_unticked = "1 unticked in Acceptance Criteria".to_owned();
    test_tools.cards.merge_waits.insert(key, one_unticked);
    forget_minute_pass(&test_tools);
    let new_reason = check_once(&test_tools);

    assert_eq!(
        first,
        "card open after merge DEMO-KB-007: 2 unticked in Acceptance Criteria (hub -)"
    );
    assert_eq!(same_reason, "timeout (hub -)");
    assert_eq!(
        new_reason,
        "card open after merge DEMO-KB-007: 1 unticked in Acceptance Criteria (hub -)"
    );
}

/// `run_next` must name finished sessions and leave them open, so the
/// hub decides when to run `run_clean`. A minute pass that closed them
/// itself once closed a worker that had moved to another card and asked
/// for a pull request approval, and the user waited on a request that
/// no longer existed.
#[test]
fn run_next_only_lists_finished_sessions() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(
        first,
        "to-close demo-kb-001-impl: DEMO-KB-001 done; run hub clean"
    );
    assert_eq!(
        second,
        "to-park demo-kb-007-impl: DEMO-KB-007 in-review; run hub clean"
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
    assert!(test_tools.cards.links.borrow().is_empty());
    assert!(!test_tools.state_folder().join("hub/parked").exists());
}

/// A worker that started a wait still has a job to finish, such as a
/// merge once CI passes. Listed `to-park`, a hub that trusts the line
/// parks it in the middle of that job.
#[test]
fn run_next_keeps_worker_waiting_on_job() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    let wait = WaitRequest {
        name: "demo-kb-007-impl".parse().unwrap(),
        pid: Some(std::process::id()),
        file: None,
        deadline_minutes: 30,
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_wait(&test_tools.run(), &wait, &now).unwrap();

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub -)");
}

/// The hub must hear about a finished session once. Listing it again on
/// every minute pass costs the hub a turn each minute until it runs
/// `run_clean`. A session that leaves that state and comes back must be
/// listed again, or a reopened worker that finishes a second time stays
/// hidden.
#[test]
fn run_next_lists_each_finished_session_once() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );

    let listed = check_once(&test_tools);
    forget_minute_pass(&test_tools);
    let next_pass = check_once(&test_tools);
    // The card returns to work, so the worker leaves the listed state.
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Active);
    forget_minute_pass(&test_tools);
    let working_pass = check_once(&test_tools);
    // The card's work is over again.
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Done);
    forget_minute_pass(&test_tools);
    let finished_again = check_once(&test_tools);

    assert_eq!(
        listed,
        "to-close demo-kb-001-impl: DEMO-KB-001 done; run hub clean"
    );
    assert_eq!(next_pass, "timeout (hub -)");
    assert_eq!(working_pass, "timeout (hub -)");
    assert_eq!(
        finished_again,
        "to-close demo-kb-001-impl: DEMO-KB-001 done; run hub clean"
    );
}

/// An old hub that `run_clean` keeps while the user is in its pane must
/// be named again once the user leaves. Otherwise its tab stays open
/// until someone closes it by hand.
#[test]
fn run_next_relists_hub_kept_for_focus() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_kanban-hub-3".to_owned()),
        ..make_agent("kanban-hub-3", AgentStatus::Idle)
    });
    let handoff = r#"{"at":"2026-11-11T22:00:00Z","event":"handoff","old":"kanban-hub-3","old_session":"ses_kanban-hub-3","tab":"w1:t-kanban-hub-3","new":"kanban-hub-4"}"#;
    fs::write(test_tools.run_path().join("events.jsonl"), handoff).unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let listed = check_once(&test_tools);
    // The user steps into the old hub's pane as the hub runs clean.
    test_tools.herdr.agents[0].focused = true;
    let kept = run_clean(&test_tools.tools(), &test_tools.run(), false, &now).unwrap();
    // The user leaves the pane.
    test_tools.herdr.agents[0].focused = false;
    forget_minute_pass(&test_tools);
    let named_again = check_once(&test_tools);

    assert_eq!(listed, "to-close kanban-hub-3: handed off; run hub clean");
    assert_eq!(
        kept.lines,
        ["kept kanban-hub-3: user in pane", "nothing to close"]
    );
    assert_eq!(named_again, listed);
}

/// An old hub kept because a busy shell shares its tab is named once.
/// Naming it again after each clean wakes the hub for nothing while the
/// shell runs.
#[test]
fn run_next_names_shell_kept_hub_once() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_kanban-hub-3".to_owned()),
        ..make_agent("kanban-hub-3", AgentStatus::Idle)
    });
    // A shell whose process the fake cannot read counts as busy.
    test_tools.herdr.on_list_panes = Some(Box::new(|| {
        vec![Pane {
            pane_id: "w1:p-shell".to_owned(),
            tab_id: "w1:t-kanban-hub-3".to_owned(),
            focused: false,
            has_agent: false,
        }]
    }));
    let handoff = r#"{"at":"2026-11-11T22:00:00Z","event":"handoff","old":"kanban-hub-3","old_session":"ses_kanban-hub-3","tab":"w1:t-kanban-hub-3","new":"kanban-hub-4"}"#;
    fs::write(test_tools.run_path().join("events.jsonl"), handoff).unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let listed = check_once(&test_tools);
    let kept = run_clean(&test_tools.tools(), &test_tools.run(), false, &now).unwrap();
    forget_minute_pass(&test_tools);
    let after_clean = check_once(&test_tools);

    assert_eq!(listed, "to-close kanban-hub-3: handed off; run hub clean");
    assert_eq!(
        kept.lines,
        [
            "kept kanban-hub-3: shell in use in pane w1:p-shell",
            "nothing to close"
        ]
    );
    assert_eq!(after_clean, "timeout (hub -)");
}

/// A finished worker over the handoff limit gets no handoff ask. The
/// ask makes a worker the user is reviewing write a handoff nobody
/// needs, and once `run_clean` parks it, the held ask reopens it.
#[test]
fn run_next_skips_handoff_of_finished_worker() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    let folder = test_tools.path().to_owned();
    let step = OpenCodeRow {
        session: "ses_demo-kb-007-impl",
        kind: "assistant",
        updated_ms: 0,
        data: json!({"tokens": {"input": 152_000, "cache": {"read": 0, "write": 0}}}),
    };
    write_opencode_db(&test_tools.build_opencode_path(), &[step]);
    write_opencode_session(
        &test_tools.build_opencode_path(),
        "ses_demo-kb-007-impl",
        &folder,
    );

    let first = check_once(&test_tools);
    forget_minute_pass(&test_tools);
    check_once(&test_tools);

    assert_eq!(
        first,
        "to-park demo-kb-007-impl: DEMO-KB-007 in-review; run hub clean"
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
    assert!(test_tools.herdr.prompts.borrow().is_empty());
}

/// Session reviews are off by default, since the user does not want
/// every hub starting new sessions. With no `--start-reviews`, a due
/// review must start nothing.
#[test]
fn run_next_starts_no_review_without_flag() {
    let mut test_tools = TestTools::new();
    add_due_review(&mut test_tools);

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub -)");
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
}

/// With `--start-reviews`, every hub that hands off gets a session
/// review, which hubs used to start by hand at high effort. The review
/// waits until the old hub's tab is gone, since its handoff tells the
/// reviewer so, and starts only once. A second start would review the
/// same hub twice.
#[test]
fn run_next_starts_review_once_old_closes() {
    let mut test_tools = TestTools::new();
    let review = add_due_review(&mut test_tools);
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_kanban-hub-1".to_owned()),
        ..make_agent("kanban-hub-1", AgentStatus::Working)
    });

    let while_open = check_once_starting_reviews(&test_tools);
    test_tools
        .herdr
        .agents
        .retain(|agent| agent.name != "kanban-hub-1");
    let after_close = check_once_starting_reviews(&test_tools);
    let next_check = check_once_starting_reviews(&test_tools);

    assert_eq!(while_open, "timeout (hub -)");
    assert_eq!(after_close, "review started review-kanban-hub-1 (hub -)");
    assert_eq!(next_check, "timeout (hub -)");
    let created_tabs = test_tools.herdr.created_tabs.borrow();
    assert_eq!(created_tabs.len(), 1);
    assert_eq!(created_tabs[0].0, "w1");
    assert_eq!(created_tabs[0].1.label, "review-kanban-hub-1");
    assert_eq!(
        test_tools.herdr.started.borrow()[0].args[..2],
        ["--model", "claude-code/claude-opus-5-5#high"]
    );
    let prompts = test_tools.herdr.prompts.borrow();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].0, "review-kanban-hub-1");
    assert!(prompts[0].1.contains(&review.display().to_string()));
}

/// A review session's title is its name and then the heading of its
/// review handoff, which names the hub it reviews. Without the name,
/// the user cannot find the review by the name Herdr shows.
#[test]
fn start_due_review_titles_review_session() {
    let mut test_tools = TestTools::new();
    let review = add_due_review(&mut test_tools);
    fs::create_dir_all(review.parent().unwrap()).unwrap();
    fs::write(
        &review,
        "# Handoff: session review of the hub kanban-hub-1\n",
    )
    .unwrap();

    check_once_starting_reviews(&test_tools);

    assert_eq!(
        test_tools.herdr.started.borrow()[0].args,
        [
            "--model",
            "claude-code/claude-opus-5-5#high",
            "--title",
            "review-kanban-hub-1 session review of the hub kanban-hub-1",
            "--auto"
        ]
    );
}

/// An older `hub` recorded reviews of Pi hubs and then skipped them.
/// session-review now reads Pi sessions, so such a review must start
/// like any other, or that hub is never reviewed.
#[test]
fn start_due_review_starts_pi_hub_review() {
    let mut test_tools = TestTools::new();
    add_due_review(&mut test_tools);
    let events = test_tools.run_path().join("events.jsonl");
    let mut handoff: Value = serde_json::from_str(&fs::read_to_string(&events).unwrap()).unwrap();
    handoff["old_session"] = json!("/x/sessions/2026-11-11T22-00-00-000Z_0a1b.jsonl");
    handoff["old_program"] = json!("pi");
    fs::write(&events, format!("{handoff}\n")).unwrap();

    let line = check_once_starting_reviews(&test_tools);

    assert_eq!(line, "review started review-kanban-hub-1 (hub -)");
}

/// A review that cannot start must reach the hub once, with the file
/// to start it from, or nobody reviews that hub. Trying again on every
/// check would print the same failure every 5 seconds.
#[test]
fn run_next_reports_failed_review_start_once() {
    let mut test_tools = TestTools::new();
    let review = add_due_review(&mut test_tools);
    test_tools
        .herdr
        .fail_next("create_tab", make_refusal(HerdrCode::Other(String::new())));

    let failed = check_once_starting_reviews(&test_tools);
    let next_check = check_once_starting_reviews(&test_tools);

    assert_eq!(
        failed,
        format!(
            "review not started for kanban-hub-1: Herdr said no; start it from {} with herdr-handoff (hub -)",
            review.display()
        )
    );
    assert_eq!(next_check, "timeout (hub -)");
}

/// A machine can hold several run folders, so a review that cannot
/// start because `rules.md` names no model must say which `rules.md`
/// to fix.
#[test]
fn run_next_names_rules_path_without_model() {
    let mut test_tools = TestTools::new();
    add_due_review(&mut test_tools);
    let rules = test_tools.run_path().join("rules.md");
    fs::write(&rules, "- start hubs on the user's pick\n").unwrap();

    let failed = check_once_starting_reviews(&test_tools);

    let reason = format!("{} has no live --model '...' rule", rules.display());
    assert!(failed.contains(&reason), "{failed}");
}

/// The review may already run, started by hand or by a `run_next`
/// whose line was never recorded because a newer one replaced it.
/// Starting it again would review the same hub twice, so a running
/// review must be recorded even though it prints no line.
#[test]
fn run_next_skips_review_already_running() {
    let mut test_tools = TestTools::new();
    add_due_review(&mut test_tools);
    test_tools
        .herdr
        .agents
        .push(make_agent("review-kanban-hub-1", AgentStatus::Working));

    let line = check_once_starting_reviews(&test_tools);
    // Once the review session is gone, the recorded start must still stop
    // a later check from starting a second one.
    test_tools
        .herdr
        .agents
        .retain(|agent| agent.name != "review-kanban-hub-1");
    let later_line = check_once_starting_reviews(&test_tools);

    assert_eq!(line, "timeout (hub -)");
    assert_eq!(later_line, "timeout (hub -)");
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
}

/// A hub started without `run_handoff` leaves the older hub open, and
/// nothing closes it or starts its review. The new hub must hear once
/// which command repairs that, not on every check.
#[test]
fn run_next_names_unadopted_hub_once() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        make_agent("kanban-hub-3", AgentStatus::Working),
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(
        first,
        "no hub handoff for kanban-hub-3 -> hub adopt kanban-hub-3 (hub -)"
    );
    assert_eq!(second, "timeout (hub -)");
}

/// A hub that missed the reminder used to leave the older hub open for
/// good, since the reminder was spent for the whole run. Each new hub
/// must hear once of every older hub still open.
#[test]
fn run_next_reminds_each_new_hub_once() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        make_agent("kanban-hub-3", AgentStatus::Working),
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());
    check_once(&test_tools);
    test_tools.herdr.agents[0] = make_agent("kanban-hub-5", AgentStatus::Working);
    test_tools.own_pane = Some("w1:kanban-hub-5".to_owned());

    let line = check_once(&test_tools);

    assert_eq!(
        line,
        "no hub handoff for kanban-hub-3 -> hub adopt kanban-hub-3 (hub -)"
    );
}
