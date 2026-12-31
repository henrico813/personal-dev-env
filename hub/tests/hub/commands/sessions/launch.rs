//! Tests of `hub launch`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use hub::external::cards::{CardNote, SkippedNote, Stage};
use hub::external::herdr::{Agent, AgentKind, AgentStatus, HerdrCode, Workspace};
use hub::external::programs::{SessionRef, pi};
use hub::sessions::launching::{LaunchMode, LaunchRequest, WorkerStart, run_launch};
use hub::shared::HubError;
use serde_json::{Value, json};

use crate::commands::{make_invocation, run_hub};
use crate::common::{
    OpenCodeRow, TestTools, make_agent, make_opencode_session, make_refusal, make_time,
    read_events, read_script_calls, write_opencode_db,
};

/// A launch with `--model` starts a worker on that model. Read as a
/// successor, it would start the caller's own model and clear the
/// caller's pane.
#[test]
fn launch_with_model_starts_worker_on_it() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("kanban-hub", AgentStatus::Working)];
    test_tools.own_pane = Some("w1:kanban-hub".to_owned());
    test_tools.herdr.workspaces = vec![Workspace {
        workspace_id: "w1".to_owned(),
        label: "kanban".to_owned(),
    }];
    let handoff = test_tools.path().join("impl.md");
    std::fs::write(&handoff, "# Handoff: build it\n").unwrap();
    let run = test_tools.run_path();
    let args = [
        "launch",
        "docs-fix",
        handoff.to_str().unwrap(),
        "--model",
        "github-copilot/claude-sonnet-5#high",
        "--run",
        run.to_str().unwrap(),
    ];

    run_hub(&make_invocation(&test_tools), &args).unwrap();

    assert_eq!(
        test_tools.herdr.started.borrow()[0].args[..2],
        ["--model", "github-copilot/claude-sonnet-5#high"]
    );
    assert!(test_tools.herdr.cleared.borrow().is_empty());
}

/// The model a hub passes for its workers.
const MODEL: &str = "github-copilot/claude-sonnet-5#high";

/// A hub `kanban-hub` in workspace `w1`, labelled `kanban`, a workspace
/// `w2` labelled `DEMO-KB-007 approvals`, the card DEMO-KB-007 ready
/// to start, the card DEMO-KB-009 in progress and a handoff file,
/// whose path it returns.
fn make_launch_tools() -> (TestTools, PathBuf) {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("kanban-hub", AgentStatus::Working)];
    test_tools.own_pane = Some("w1:kanban-hub".to_owned());
    test_tools.herdr.workspaces = vec![
        Workspace {
            workspace_id: "w1".to_owned(),
            label: "kanban".to_owned(),
        },
        Workspace {
            workspace_id: "w2".to_owned(),
            label: "DEMO-KB-007 approvals".to_owned(),
        },
    ];
    test_tools.cards.stages = BTreeMap::from([
        ("DEMO-KB-007".to_owned(), Stage::Todo),
        ("DEMO-KB-009".to_owned(), Stage::Active),
    ]);
    let handoff = test_tools.path().join("impl.md");
    fs::write(&handoff, "# Handoff: build it\n").unwrap();
    (test_tools, handoff)
}

/// Runs `run_launch` for WORKER with HANDOFF and `MODEL`, and in the
/// workspace LABEL when one is given.
fn launch_worker(
    test_tools: &TestTools,
    worker: &str,
    handoff: &Path,
    workspace: Option<&str>,
) -> Result<Vec<String>, HubError> {
    let request = LaunchRequest {
        name: worker.parse().unwrap(),
        handoff: handoff.to_owned(),
        mode: LaunchMode::Worker {
            start: WorkerStart::OpenCode {
                model: MODEL.to_owned(),
            },
            workspace: workspace.map(str::to_owned),
        },
        cwd: test_tools.path().to_owned(),
    };
    run_launch(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time("2026-11-11T22:14:00+00:00[UTC]"),
    )
    .map(|outcome| outcome.lines)
}

/// A card's worker opens in its card's workspace, else in a new one
/// named after the card, and work with no card in the hub's own, as the
/// hub skill's sidebar rule says. A worker in the wrong place is
/// lost in the user's sidebar.
#[test]
fn run_launch_opens_worker_by_sidebar_rule() {
    /// Where the worker opened.
    #[derive(Debug, PartialEq)]
    enum Opened {
        /// A new tab in the workspace with this ID.
        Tab(String),
        /// A new workspace with this label.
        Workspace(String),
    }
    struct Case {
        name: &'static str,
        worker: &'static str,
        workspace: Option<&'static str>,
        opened: Opened,
    }
    let cases = [
        Case {
            name: "card-workspace",
            worker: "demo-kb-007-impl",
            workspace: None,
            opened: Opened::Tab("w2".to_owned()),
        },
        Case {
            name: "new-card-workspace",
            worker: "demo-kb-009-plan-2",
            workspace: None,
            opened: Opened::Workspace("demo-kb-009 plan-2".to_owned()),
        },
        Case {
            name: "given-workspace",
            worker: "demo-kb-009-plan-2",
            workspace: Some("Kanban"),
            opened: Opened::Tab("w1".to_owned()),
        },
        Case {
            name: "given-new-workspace",
            worker: "demo-kb-009-plan-2",
            workspace: Some("docs"),
            opened: Opened::Workspace("docs".to_owned()),
        },
        Case {
            name: "no-card",
            worker: "docs-fix",
            workspace: None,
            opened: Opened::Tab("w1".to_owned()),
        },
    ];

    for case in cases {
        let (test_tools, handoff) = make_launch_tools();

        launch_worker(&test_tools, case.worker, &handoff, case.workspace).unwrap();

        let tabs = test_tools.herdr.created_tabs.borrow();
        let workspaces = test_tools.herdr.created_workspaces.borrow();
        let opened = match (tabs.as_slice(), workspaces.as_slice()) {
            ([(workspace_id, _)], []) => Opened::Tab(workspace_id.clone()),
            ([], [place]) => Opened::Workspace(place.label.clone()),
            _ => panic!("{}: expected one tab or one workspace", case.name),
        };
        assert_eq!(opened, case.opened, "{}", case.name);
    }
}

/// A card ready to start moves into progress before its worker
/// starts, so `card board` counts the work. A card already in progress
/// is not moved again, since the card program refuses that move and
/// a second worker on the card would fail to start.
#[test]
fn run_launch_activates_only_todo_cards() {
    let cases = [
        ("todo", "demo-kb-007-impl", vec!["DEMO-KB-007"]),
        ("active", "demo-kb-009-impl", vec![]),
    ];

    for (case_name, worker, moves) in cases {
        let (test_tools, handoff) = make_launch_tools();

        launch_worker(&test_tools, worker, &handoff, None).unwrap();

        assert_eq!(*test_tools.cards.moves.borrow(), moves, "{case_name}");
    }
}

/// The started worker gets a prompt to read its handoff, the card gets
/// the handoff note and the worker's session, `notes.md` gets a line,
/// and the run's log records the worker for the watch. Without them the
/// worker starts without its brief, the hub cannot find the work again
/// after it hands off, and the watch never prods the worker.
#[test]
fn run_launch_prompts_and_records_worker() {
    let (test_tools, handoff) = make_launch_tools();

    launch_worker(&test_tools, "demo-kb-007-impl", &handoff, None).unwrap();

    let prompts = test_tools.herdr.prompts.borrow();
    assert!(prompts[0].1.contains(&handoff.display().to_string()));
    let note = format!("Handoff {}", handoff.display());
    assert_eq!(
        *test_tools.cards.notes.borrow(),
        [("DEMO-KB-007".to_owned(), note)]
    );
    assert_eq!(
        *test_tools.cards.links.borrow(),
        [("DEMO-KB-007".to_owned(), "demo-kb-007-impl".to_owned())]
    );
    let notes = fs::read_to_string(test_tools.run_path().join("notes.md")).unwrap();
    assert!(notes.contains("started demo-kb-007-impl ("));
    let events = read_events(&test_tools.run_path());
    assert_eq!(events[0]["event"], "worker_added");
    assert_eq!(events[0]["name"], "demo-kb-007-impl");
    assert_eq!(events[0]["source"], "launch");
}

/// A worker's session title is its agent name, then its card's title,
/// or without a card its handoff's heading. Without the name, the user
/// cannot find the session by the name Herdr shows, and without the
/// words after it a title does not say what the session works on.
/// Herdr refuses a start with a control character in an argument, so
/// one in a heading must not reach the title.
#[test]
fn run_launch_titles_session_with_its_work() {
    struct Case {
        name: &'static str,
        worker: &'static str,
        handoff: &'static str,
        title: &'static str,
    }
    let cases = [
        Case {
            name: "card-title",
            worker: "demo-kb-007-impl",
            handoff: "# Handoff: build it\n",
            title: "demo-kb-007-impl Retry failed uploads",
        },
        Case {
            name: "handoff-heading",
            worker: "docs-fix",
            handoff: "# Handoff: fix the docs\n",
            title: "docs-fix fix the docs",
        },
        Case {
            name: "long-heading-ends-at-a-word",
            worker: "docs-fix",
            handoff: "# Handoff: retry failed uploads and report every late one, then stop\n",
            title: "docs-fix retry failed uploads and report every late one",
        },
        Case {
            name: "control-character-ends-a-word",
            worker: "docs-fix",
            handoff: "# Handoff: fix\u{7}the docs\n",
            title: "docs-fix fix the docs",
        },
        Case {
            name: "no-heading",
            worker: "docs-fix",
            handoff: "Fix the docs.\n",
            title: "docs-fix",
        },
    ];

    for case in cases {
        let (mut test_tools, handoff) = make_launch_tools();
        let card = CardNote {
            title: "Retry failed uploads".to_owned(),
            ..CardNote::default()
        };
        test_tools
            .cards
            .card_notes
            .insert("DEMO-KB-007".to_owned(), card);
        fs::write(&handoff, case.handoff).unwrap();

        launch_worker(&test_tools, case.worker, &handoff, None).unwrap();

        assert_eq!(
            test_tools.herdr.started.borrow()[0].args,
            ["--model", MODEL, "--title", case.title, "--auto"],
            "{}",
            case.name
        );
    }
}

/// A worker near its context limit starts its own successor. The
/// successor opens in a new tab beside the worker, not by the sidebar
/// rule, on the worker's model and effort, so the work goes on as it
/// was. The worker's "needs you" mark goes, or `hub clean` keeps it
/// open as waiting on the user after the successor took over. The
/// watch saves it as never to be asked again. The successor's
/// `worker_added` line names the caller, so the watch stops watching
/// it, since its successor owes the report now.
#[test]
fn run_launch_successor_takes_over_from_caller() {
    let (mut test_tools, handoff) = make_launch_tools();
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_007".to_owned()),
        workspace_id: "w3".to_owned(),
        pane_id: "w3:demo-kb-007-impl".to_owned(),
        marked: true,
        ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
    });
    let reply = OpenCodeRow {
        session: "ses_007",
        kind: "assistant",
        updated_ms: 0,
        data: json!({"model": {"providerID": "claude-code", "id": "claude-opus-5-5", "variant": "high"}}),
    };
    write_opencode_db(&test_tools.build_opencode_path(), &[reply]);
    test_tools.own_session = Some(make_opencode_session("ses_007"));
    let request = LaunchRequest {
        name: "demo-kb-007-impl-2".parse().unwrap(),
        handoff,
        mode: LaunchMode::Successor,
        cwd: test_tools.path().to_owned(),
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    run_launch(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap();

    assert_eq!(test_tools.herdr.created_tabs.borrow()[0].0, "w3");
    assert_eq!(
        test_tools.herdr.started.borrow()[0].args[..2],
        ["--model", "claude-code/claude-opus-5-5#high"]
    );
    assert_eq!(*test_tools.herdr.cleared.borrow(), ["w3:demo-kb-007-impl"]);
    let asks = fs::read_to_string(test_tools.state_folder().join("hub/handoff-asks.json")).unwrap();
    let asks: BTreeMap<String, u64> = serde_json::from_str(&asks).unwrap();
    assert_eq!(asks.get("ses_007"), Some(&u64::MAX));
    assert_eq!(
        read_events(&test_tools.run_path())[0]["after"],
        "demo-kb-007-impl"
    );
}

/// Workers always run OpenCode, so a Pi caller's model, such as
/// `claude-bridge/claude-haiku-5-5`, would start a broken successor. A
/// Pi caller must be refused before the card moves or a tab opens.
#[test]
fn run_launch_refuses_pi_successor() {
    let (mut test_tools, handoff) = make_launch_tools();
    let session = test_tools.path().join("caller.jsonl");
    let reply = r#"{"type":"message","id":"a1","parentId":null,"message":{"role":"assistant","provider":"claude-bridge","model":"claude-haiku-5-5","usage":{"input":10,"output":2,"cacheRead":0,"cacheWrite":0},"stopReason":"stop"}}"#;
    fs::write(&session, format!("{reply}\n")).unwrap();
    let session = session.display().to_string();
    test_tools.herdr.agents.push(Agent {
        kind: AgentKind::Pi,
        session_id: Some(session.clone()),
        ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
    });
    test_tools.own_session = Some(SessionRef {
        program: pi::PROGRAM,
        id: session,
    });
    let request = LaunchRequest {
        name: "demo-kb-007-impl-2".parse().unwrap(),
        handoff,
        mode: LaunchMode::Successor,
        cwd: test_tools.path().to_owned(),
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let error = run_launch(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap_err();

    assert_eq!(
        error.to_string(),
        "hub cannot launch a successor from a Pi session yet"
    );
    assert!(test_tools.cards.moves.borrow().is_empty());
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
    assert!(test_tools.herdr.started.borrow().is_empty());
}

/// Each refusal comes before any tab, workspace, agent, card change or
/// `notes.md` line, so the hub fixes the cause and runs the same command
/// again with nothing to clean up. A rerun for a worker that already
/// runs must not start a second one.
#[test]
fn run_launch_changes_nothing_when_check_fails() {
    struct Case {
        name: &'static str,
        worker: &'static str,
        /// The handoff file name, where only `impl.md` exists.
        handoff: &'static str,
        live: &'static [&'static str],
        move_error: Option<&'static str>,
        in_hub_pane: bool,
    }
    let cases = [
        Case {
            name: "missing-handoff",
            worker: "demo-kb-007-impl",
            handoff: "gone.md",
            live: &[],
            move_error: None,
            in_hub_pane: true,
        },
        Case {
            name: "live-worker",
            worker: "demo-kb-007-impl",
            handoff: "impl.md",
            live: &["demo-kb-007-impl"],
            move_error: None,
            in_hub_pane: true,
        },
        Case {
            name: "refused-move",
            worker: "demo-kb-007-impl",
            handoff: "impl.md",
            live: &[],
            move_error: Some("the limit is 8"),
            in_hub_pane: true,
        },
        Case {
            name: "no-card-outside-hub-pane",
            worker: "docs-fix",
            handoff: "impl.md",
            live: &[],
            move_error: None,
            in_hub_pane: false,
        },
    ];

    for case in cases {
        let (mut test_tools, _) = make_launch_tools();
        let live = case
            .live
            .iter()
            .map(|name| make_agent(name, AgentStatus::Idle));
        test_tools.herdr.agents.extend(live);
        test_tools.cards.move_error = case.move_error.map(str::to_owned);
        if !case.in_hub_pane {
            test_tools.own_pane = None;
        }
        let handoff = test_tools.path().join(case.handoff);

        launch_worker(&test_tools, case.worker, &handoff, None).unwrap_err();

        assert!(
            test_tools.herdr.created_tabs.borrow().is_empty(),
            "{}",
            case.name
        );
        assert!(
            test_tools.herdr.created_workspaces.borrow().is_empty(),
            "{}",
            case.name
        );
        assert!(
            test_tools.herdr.started.borrow().is_empty(),
            "{}",
            case.name
        );
        assert!(test_tools.cards.moves.borrow().is_empty(), "{}", case.name);
        assert!(test_tools.cards.notes.borrow().is_empty(), "{}", case.name);
        assert!(test_tools.cards.links.borrow().is_empty(), "{}", case.name);
        assert!(
            !test_tools.run_path().join("notes.md").exists(),
            "{}",
            case.name
        );
    }
}

/// A card whose note gave no answer may still exist. Started as a
/// session with no card, its worker would leave the card unmoved, so
/// the launch must refuse before any step and name the note to check.
#[test]
fn run_launch_refuses_skipped_card() {
    let (mut test_tools, handoff) = make_launch_tools();
    test_tools.cards.skipped = vec![SkippedNote {
        key: "DEMO-KB-007".parse().unwrap(),
        path: "/v/Demo/DEMO-KB-007 Retry.md".to_owned(),
    }];

    let error = launch_worker(&test_tools, "demo-kb-007-impl", &handoff, None).unwrap_err();

    let HubError::NotDone(message) = &error else {
        panic!("expected a not done error, got {error}");
    };
    assert_eq!(
        message,
        "card skipped /v/Demo/DEMO-KB-007 Retry.md, which gave no answer; launch again later"
    );
    assert!(test_tools.cards.moves.borrow().is_empty());
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
    assert!(test_tools.herdr.started.borrow().is_empty());
}

/// A name such as `demo-kb-404-impl` may be a typo for a card's worker,
/// or work such as `merge-553` that only looks like one. It starts with
/// no card, and the warning tells the hub which it got. The missing
/// card only warns, so the worker still starts, gets the handoff and
/// links nothing.
#[test]
fn run_launch_warns_when_card_is_missing() {
    let (test_tools, handoff) = make_launch_tools();

    let lines = launch_worker(&test_tools, "demo-kb-404-impl", &handoff, None).unwrap();

    assert_eq!(
        lines[1],
        "card list shows no DEMO-KB-404, so no card is linked"
    );
    assert!(test_tools.cards.links.borrow().is_empty());
    assert_eq!(test_tools.herdr.created_tabs.borrow().len(), 1);
    assert_eq!(test_tools.herdr.started.borrow().len(), 1);
    assert_eq!(test_tools.herdr.prompts.borrow()[0].0, "demo-kb-404-impl");
}

/// A failure after the card moved or the worker started names each step
/// that finished, so the hub redoes only the rest by hand. A rerun
/// refuses, since the worker already runs, so this text is the hub's
/// only guide.
#[test]
fn run_launch_error_names_finished_steps() {
    struct Case {
        name: &'static str,
        agy: bool,
        herdr_failure: Option<&'static str>,
        note_error: Option<&'static str>,
        link_error: Option<&'static str>,
        done: &'static str,
    }
    let cases = [
        Case {
            name: "start-fails-after-move",
            agy: false,
            herdr_failure: Some("start_agent"),
            note_error: None,
            link_error: None,
            done: "moved DEMO-KB-007 to active",
        },
        Case {
            name: "card-note-fails",
            agy: false,
            herdr_failure: None,
            note_error: Some("card: vault is offline"),
            link_error: None,
            done: "started demo-kb-007-impl, recorded the worker, sent the handoff prompt",
        },
        Case {
            name: "session-link-fails",
            agy: false,
            herdr_failure: None,
            note_error: None,
            link_error: Some("card: no session yet"),
            done: "started demo-kb-007-impl, recorded the worker, sent the handoff prompt, added the card note",
        },
    ];

    for case in cases {
        let (mut test_tools, handoff) = make_launch_tools();
        if let Some(method) = case.herdr_failure {
            let refusal = make_refusal(HerdrCode::Other(String::new()));
            test_tools.herdr.fail_next(method, refusal);
        }
        test_tools.cards.note_error = case.note_error.map(str::to_owned);
        test_tools.cards.link_error = case.link_error.map(str::to_owned);

        let launched = if case.agy {
            launch_agy_worker(&test_tools, "demo-kb-007-impl", &handoff, test_tools.path())
        } else {
            launch_worker(&test_tools, "demo-kb-007-impl", &handoff, None)
        };
        let error = launched.unwrap_err();

        let HubError::PartlyDone { done, .. } = &error else {
            panic!("{}: expected a partly done error, got {error}", case.name);
        };
        assert_eq!(done, case.done, "{}", case.name);
    }
}

/// The Antigravity model the fake routing script prints.
const AGY_MODEL: &str = "claude-opus-5-5-low";

/// Writes a routing script that prints `AGY_MODEL`.
fn write_agy_route(test_tools: &TestTools) {
    let routed = json!({"model": AGY_MODEL, "run_id": "rt-7f3a2c"});
    test_tools.write_script("route", &format!("{routed}\n"), "", 0);
}

/// Runs `run_launch` for an Antigravity worker in CWD, on the model a
/// routing script that prints `AGY_MODEL` picks for `orchestrator`.
fn launch_agy_worker(
    test_tools: &TestTools,
    worker: &str,
    handoff: &Path,
    cwd: &Path,
) -> Result<Vec<String>, HubError> {
    write_agy_route(test_tools);
    let request = LaunchRequest {
        name: worker.parse().unwrap(),
        handoff: handoff.to_owned(),
        mode: LaunchMode::Worker {
            start: WorkerStart::Agy {
                model: None,
                kind: "orchestrator".to_owned(),
            },
            workspace: None,
        },
        cwd: cwd.to_owned(),
    };
    run_launch(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time("2026-11-11T22:14:00+00:00[UTC]"),
    )
    .map(|outcome| outcome.lines)
}

/// An Antigravity worker in a new folder must skip tool approval and
/// folder trust prompts, or it waits for a person who is not there. The
/// trusted folder must reach Antigravity unchanged, or the trust prompt
/// comes back.
#[test]
fn run_launch_starts_agy_skipping_both_prompts() {
    let (test_tools, handoff) = make_launch_tools();
    let folder = test_tools.path().join("new-worktree");
    fs::create_dir(&folder).unwrap();

    launch_agy_worker(&test_tools, "docs-agy", &handoff, &folder).unwrap();

    let started = test_tools.herdr.started.borrow();
    assert_eq!(started[0].kind, "agy");
    assert_eq!(
        started[0].args[2..4],
        ["--dangerously-skip-permissions", "--settings"]
    );
    let settings: Value = serde_json::from_str(&started[0].args[4]).unwrap();
    assert_eq!(
        settings["trustedWorkspaces"],
        json!([folder.to_str().unwrap()])
    );
}

/// An agy launch with no --model must run the model the routing table
/// gives its job kind, not Antigravity's default model, which the table
/// does not choose.
#[test]
fn launch_agy_runs_model_routed_for_kind() {
    let (test_tools, handoff) = make_launch_tools();
    write_agy_route(&test_tools);
    let run = test_tools.run_path();
    let args = [
        "launch",
        "docs-agy",
        handoff.to_str().unwrap(),
        "--harness",
        "agy",
        "--kind",
        "code-review",
        "--run",
        run.to_str().unwrap(),
    ];

    let lines = run_hub(&make_invocation(&test_tools), &args).unwrap();

    let calls = read_script_calls(&test_tools.path().join("route"));
    assert_eq!(calls, [["code-review", "--start", "agy-cli"]]);
    assert_eq!(
        test_tools.herdr.started.borrow()[0].args[..2],
        ["--model", AGY_MODEL]
    );
    assert!(lines[0].ends_with(&format!("in agy on {AGY_MODEL}")));
}

/// When the routing script finds no model, the launch must stop before
/// it moves the card or starts anything, and show the script's reason,
/// so the hub can rerun it once a model is back.
#[test]
fn launch_agy_stops_before_changes_without_model() {
    let (test_tools, handoff) = make_launch_tools();
    let why = "pde_route: no model left for kind orchestrator";
    test_tools.write_script("route", "", why, 1);
    let run = test_tools.run_path();
    let args = [
        "launch",
        "demo-kb-007-impl",
        handoff.to_str().unwrap(),
        "--harness",
        "agy",
        "--run",
        run.to_str().unwrap(),
    ];

    let error = run_hub(&make_invocation(&test_tools), &args).unwrap_err();

    assert!(error.to_string().contains(why), "{error}");
    assert!(test_tools.herdr.started.borrow().is_empty());
    assert_eq!(test_tools.cards.stages["DEMO-KB-007"], Stage::Todo);
}

/// Antigravity has no title flag, so `/rename` goes first, without a
/// wait, and the handoff prompt after it. A card's agy worker gets no
/// session link, since Herdr reports no session ID and `card link`
/// would fail every launch, but it still gets its card note.
#[test]
fn run_launch_renames_agy_skips_link() {
    let (mut test_tools, handoff) = make_launch_tools();
    let card = CardNote {
        title: "Retry failed uploads".to_owned(),
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), card);

    launch_agy_worker(&test_tools, "demo-kb-007-agy", &handoff, test_tools.path()).unwrap();

    let order = test_tools.herdr.prompt_order.borrow();
    assert_eq!(
        order[0],
        (
            "prompt_without_wait",
            "demo-kb-007-agy".to_owned(),
            "/rename demo-kb-007-agy Retry failed uploads".to_owned(),
        )
    );
    assert_eq!(order[1].0, "prompt");
    assert!(order[1].2.contains(&handoff.display().to_string()));
    assert_eq!(
        *test_tools.cards.notes.borrow(),
        [(
            "DEMO-KB-007".to_owned(),
            format!("Handoff {}", handoff.display()),
        )]
    );
    assert!(test_tools.cards.links.borrow().is_empty());
}
