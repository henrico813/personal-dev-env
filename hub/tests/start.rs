mod common;

use std::fs;
use std::path::{Path, PathBuf};

use hub::board::{read_start_model, start_confirmed_card};
use hub::commands::start::{Role, StartOptions, run_start};
use hub::external::cards::{CardNote, Stage};
use hub::external::herdr::{AgentStatus, HerdrCode, Workspace};
use hub::shared::HubError;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use common::{
    ListedFacts, TestTools, make_agent, make_refusal, make_time, read_events, read_script_calls,
};

/// The model the stand-in routing script prints.
const ROUTED_MODEL: &str = "demo/model#high";

/// The time of a start whose handoff file is `20261111-demo-1-impl.md`.
const START_TIME: &str = "2026-11-11T22:14:00+00:00[UTC]";

/// The folder the row of the project `Demo` names as its `repo`. It is
/// this crate's own folder, which exists wherever the tests run and is
/// the same for two `TestTools`, whose own folders differ.
const REPO: &str = env!("CARGO_MANIFEST_DIR");

/// A hub `demo-hub` in workspace `w1`, the ready todo card DEMO-1 of
/// the project `Demo`, the card DEMO-2 in progress and the card DEMO-3
/// done. The projects file maps `Demo` to `REPO`, and the routing
/// script `route` prints `ROUTED_MODEL` in the real script's shape.
fn make_start_tools() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("demo-hub", AgentStatus::Working)];
    test_tools.own_pane = Some("w1:demo-hub".to_owned());
    test_tools.herdr.workspaces = vec![Workspace {
        workspace_id: "w1".to_owned(),
        label: "demo".to_owned(),
    }];
    let ready = ListedFacts {
        first_criterion: "A failed upload retries.".to_owned(),
        depends_on: Vec::new(),
    };
    add_card(&mut test_tools, "DEMO-1", Stage::Todo, ready);
    add_card(
        &mut test_tools,
        "DEMO-2",
        Stage::Active,
        ListedFacts::default(),
    );
    add_card(
        &mut test_tools,
        "DEMO-3",
        Stage::Done,
        ListedFacts::default(),
    );
    write_project_row(&test_tools, REPO);
    let routed = json!({"model": ROUTED_MODEL, "effort": "high", "run_id": "rt-7f3a2c"});
    test_tools.write_script("route", &format!("{routed}\n"), "", 0);
    test_tools
}

/// Writes the projects file with the row of the project `Demo`, which
/// holds each of a row's four fields and names `repo` as its folder.
fn write_project_row(test_tools: &TestTools, repo: &str) {
    let row = format!(
        "[project.Demo]\n\
         repo = '{repo}'\n\
         default_branch = \"main\"\n\
         extra_instructions = \"Run make check before each commit.\"\n\
         goals = [\"/srv/demo-docs/roadmap.md\"]\n"
    );
    fs::write(&test_tools.projects_file, row).unwrap();
}

/// Puts the card `key` of the project `Demo` on the board in `stage`,
/// with `facts` as what `card list` says of its criteria and
/// `depends_on`.
fn add_card(test_tools: &mut TestTools, key: &str, stage: Stage, facts: ListedFacts) {
    let note = CardNote {
        title: "Retry failed uploads".to_owned(),
        project: "Demo".to_owned(),
        plans: vec!["DEMO-12 Retry uploads".to_owned()],
        context: "- Uploads fail on a slow link.".to_owned(),
        acceptance_criteria: "- [ ] A failed upload retries.".to_owned(),
        decisions: "- Retry three times.".to_owned(),
        ..CardNote::default()
    };
    test_tools.cards.stages.insert(key.to_owned(), stage);
    test_tools.cards.listed_facts.insert(key.to_owned(), facts);
    test_tools.cards.card_notes.insert(key.to_owned(), note);
}

/// A real start as `role`, on the routing script's model.
fn make_options(role: Role) -> StartOptions {
    StartOptions {
        role,
        model: None,
        dry_run: false,
        json: false,
    }
}

/// Runs `run_start` for DEMO-1 at `time`, such as `START_TIME`, and
/// returns the lines it prints.
fn start_card(
    test_tools: &TestTools,
    options: &StartOptions,
    time: &str,
) -> Result<Vec<String>, HubError> {
    run_start(
        &test_tools.tools(),
        &test_tools.run(),
        &"DEMO-1".parse().unwrap(),
        options,
        &make_time(time),
    )
    .map(|outcome| outcome.lines)
}

/// Returns the path of the handoff that a start of DEMO-1 as `impl`
/// at `START_TIME` writes.
fn build_handoff_path(test_tools: &TestTools) -> PathBuf {
    let handoffs = test_tools.state_folder().join("handoffs");
    handoffs.join("20261111-demo-1-impl.md")
}

/// Returns the name and the text of the one handoff file a start wrote.
fn read_written_handoff(test_tools: &TestTools) -> (String, String) {
    let folder = test_tools.state_folder().join("handoffs");
    let files: Vec<_> = fs::read_dir(folder).unwrap().collect();
    assert_eq!(files.len(), 1);
    let file = files[0].as_ref().unwrap().path();
    let name = file.file_name().unwrap().to_string_lossy().into_owned();
    (name, fs::read_to_string(&file).unwrap())
}

/// Fails when a card moved, a worker started or the run's log gained a
/// line. `case_name` goes into each failure's message.
fn assert_board_unchanged(test_tools: &TestTools, case_name: &str) {
    let moves = test_tools.cards.moves.borrow();
    assert!(moves.is_empty(), "{case_name}: moved {moves:?}");
    let started = test_tools.herdr.started.borrow();
    assert!(started.is_empty(), "{case_name}: started a worker");
    let events = read_events(&test_tools.run_path());
    assert!(events.is_empty(), "{case_name}: logged {events:?}");
}

/// A card that is not ready or whose project has no row is refused
/// with the first rule it breaks, in the order todo, criteria,
/// `depends_on`, paused, project. The line tells the user what to
/// fix, and a refusal that moved the card, left a handoff or started
/// a worker would make the board show work nobody does.
#[test]
fn run_start_refuses_each_unready_card() {
    struct Case {
        name: &'static str,
        project: &'static str,
        stage: Stage,
        first_criterion: &'static str,
        depends_on: &'static [&'static str],
        has_projects_file: bool,
        /// The handoff the card's pause note names, if any.
        paused_handoff: Option<&'static str>,
        /// `FILE` stands for the path of the projects file.
        refusal: &'static str,
    }
    let cases = [
        Case {
            name: "not-todo",
            project: "Demo",
            stage: Stage::Active,
            first_criterion: "",
            depends_on: &["DEMO-2"],
            has_projects_file: false,
            paused_handoff: None,
            refusal: "DEMO-1 not todo (active): only a todo card starts",
        },
        Case {
            name: "no-criteria",
            project: "Demo",
            stage: Stage::Todo,
            first_criterion: "",
            depends_on: &["DEMO-2"],
            has_projects_file: false,
            paused_handoff: None,
            refusal: "DEMO-1 no criteria: add a checkbox under Acceptance Criteria",
        },
        Case {
            name: "unfinished-dependency",
            project: "Demo",
            stage: Stage::Todo,
            first_criterion: "A failed upload retries.",
            depends_on: &["DEMO-3", "DEMO-2"],
            has_projects_file: false,
            paused_handoff: None,
            refusal: "DEMO-1 waits on DEMO-2: finish DEMO-2 or take it out of depends_on",
        },
        Case {
            name: "paused",
            project: "Demo",
            stage: Stage::Todo,
            first_criterion: "A failed upload retries.",
            depends_on: &["DEMO-3"],
            has_projects_file: false,
            paused_handoff: Some("/h/demo-1.md"),
            refusal: "DEMO-1 paused; handoff /h/demo-1.md: start it from that handoff with hub launch",
        },
        Case {
            name: "no-project-row",
            project: "Demo",
            stage: Stage::Todo,
            first_criterion: "A failed upload retries.",
            depends_on: &["DEMO-3"],
            has_projects_file: false,
            paused_handoff: None,
            refusal: "DEMO-1 project not mapped: add [project.Demo] to FILE",
        },
        Case {
            name: "other-project-row",
            project: "Demo",
            stage: Stage::Todo,
            first_criterion: "A failed upload retries.",
            depends_on: &[],
            has_projects_file: true,
            paused_handoff: None,
            refusal: "DEMO-1 project not mapped: add [project.Demo] to FILE",
        },
        Case {
            name: "project-name-with-space",
            project: "Dev Env",
            stage: Stage::Todo,
            first_criterion: "A failed upload retries.",
            depends_on: &[],
            has_projects_file: true,
            paused_handoff: None,
            refusal: "DEMO-1 project not mapped: add [project.\"Dev Env\"] to FILE",
        },
    ];

    for case in cases {
        let mut test_tools = make_start_tools();
        let facts = ListedFacts {
            first_criterion: case.first_criterion.to_owned(),
            depends_on: case
                .depends_on
                .iter()
                .map(|key| (*key).to_owned())
                .collect(),
        };
        add_card(&mut test_tools, "DEMO-1", case.stage, facts);
        let note = test_tools.cards.card_notes.get_mut("DEMO-1").unwrap();
        note.project = case.project.to_owned();
        note.paused_handoff = case.paused_handoff.map(str::to_owned);
        if case.has_projects_file {
            let row = "[project.Other]\nrepo = \"/other/repo\"\n";
            fs::write(&test_tools.projects_file, row).unwrap();
        } else {
            fs::remove_file(&test_tools.projects_file).unwrap();
        }

        let error = start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap_err();

        let file = test_tools.projects_file.display().to_string();
        let refusal = case.refusal.replace("FILE", &file);
        assert_eq!(error.to_string(), refusal, "{}", case.name);
        assert_eq!(error.exit_code(), 3, "{}", case.name);
        let handoffs = test_tools.state_folder().join("handoffs");
        assert!(!handoffs.exists(), "{}: wrote a handoff", case.name);
        assert_board_unchanged(&test_tools, case.name);
    }
}

/// The handoff holds the card's title, Context, criteria, Decisions
/// and plans and each field of the project's row. A worker starts
/// from this file, so a part left out is a rule or a goal it works
/// without.
#[test]
fn run_start_handoff_holds_card_and_row() {
    let test_tools = make_start_tools();

    start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap();

    let (_, text) = read_written_handoff(&test_tools);
    let repository = format!("- Repository: {REPO}\n");
    let parts = [
        "# Handoff: DEMO-1 Retry failed uploads",
        repository.as_str(),
        "- Default branch: main\n",
        "- Design doc or roadmap: /srv/demo-docs/roadmap.md\n",
        "\n\nRun make check before each commit.\n",
        "## Context\n\n- Uploads fail on a slow link.",
        "## Acceptance Criteria\n\n- [ ] A failed upload retries.",
        "## Decisions\n\n- Retry three times.",
        "## Linked plans\n\n- DEMO-12 Retry uploads",
        "`hub ask DEMO-1 <file>`",
    ];
    for part in parts {
        assert!(text.contains(part), "the handoff lacks {part:?}");
    }
}

/// The handoff tells the worker to wait on a long job under its own
/// name, to start that job with `setsid nohup`, and to pause its card
/// by the `herdr-handoff` skill. A wait under another name never wakes
/// this worker, a job started without `setsid nohup` can end with the
/// tool call, and a pause outside that skill can leave the card with
/// no note that names its handoff.
#[test]
fn run_start_handoff_holds_wait_and_pause() {
    let test_tools = make_start_tools();

    start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap();

    let (_, text) = read_written_handoff(&test_tools);
    let rules = [
        "`hub wait demo-1-impl --file <summary file> --deadline <minutes>`",
        "`setsid nohup bash <script> > <log> 2>&1 &`",
        "`herdr-handoff`",
        "`Paused; handoff <path>`",
    ];
    for rule in rules {
        assert!(text.contains(rule), "the handoff lacks {rule:?}");
    }
}

/// Neither the day nor the model changes the handoff's text. A rerun
/// on another model then goes on from the file the first start left,
/// with no `handoff exists` refusal.
#[test]
fn run_start_handoff_ignores_day_and_model() {
    let starts = [
        (START_TIME, None),
        ("2026-11-12T08:00:00+00:00[UTC]", Some("other/model#low")),
    ];

    let mut texts = Vec::new();
    for (time, model) in starts {
        let test_tools = make_start_tools();
        let options = StartOptions {
            model: model.map(str::to_owned),
            ..make_options(Role::Impl)
        };
        start_card(&test_tools, &options, time).unwrap();
        let (_, text) = read_written_handoff(&test_tools);
        texts.push(text);
    }

    assert_eq!(texts[0], texts[1]);
}

/// The handoff of the plan role tells its worker to write the card's
/// plan and build nothing. Only that sentence keeps a plan worker
/// from building the card and opening a pull request.
#[test]
fn run_start_plan_handoff_forbids_building() {
    let test_tools = make_start_tools();

    start_card(&test_tools, &make_options(Role::Plan), START_TIME).unwrap();

    let (_, text) = read_written_handoff(&test_tools);
    let plan_task = "Write this card's implementation plan and link it to the card. Build nothing.";
    assert!(text.contains(plan_task), "the handoff lacks {plan_task:?}");
    let impl_task = "Build this card until each acceptance criterion holds";
    assert!(!text.contains(impl_task), "the handoff holds {impl_task:?}");
}

/// A dry run prints the handoff, or its path and the model as JSON,
/// and moves no card, writes no handoff and starts no worker. Only the
/// JSON form asks the routing script, which calls a model, so the user
/// reads a card's handoff before its start at no cost.
#[test]
fn run_start_dry_run_only_prints() {
    let test_tools = make_start_tools();
    let dry_run = StartOptions {
        dry_run: true,
        ..make_options(Role::Impl)
    };
    let dry_run_json = StartOptions {
        dry_run: true,
        json: true,
        ..make_options(Role::Impl)
    };
    let route = test_tools.path().join("route");

    let text = start_card(&test_tools, &dry_run, START_TIME).unwrap();
    let calls_after_text = read_script_calls(&route);
    let json = start_card(&test_tools, &dry_run_json, START_TIME).unwrap();
    let calls_after_json = read_script_calls(&route);

    assert_eq!(text[0], "# Handoff: DEMO-1 Retry failed uploads");
    assert!(calls_after_text.is_empty());
    let printed: Value = serde_json::from_str(&json[0]).unwrap();
    let path = build_handoff_path(&test_tools);
    assert_eq!(printed["handoff"], path.display().to_string());
    assert_eq!(printed["model"], ROUTED_MODEL);
    assert_eq!(calls_after_json.len(), 1);
    let handoffs = test_tools.state_folder().join("handoffs");
    assert!(!handoffs.exists());
    assert_board_unchanged(&test_tools, "dry-run");
}

/// A plain dry run prints the whole handoff, the text a real start of
/// the card then writes. A hub saves that output as the handoff of a
/// worker in a shared workspace, so a line cut off is a rule that
/// worker never reads.
#[test]
fn run_start_dry_run_prints_written_handoff() {
    let test_tools = make_start_tools();
    let dry_run = StartOptions {
        dry_run: true,
        ..make_options(Role::Impl)
    };

    let printed = start_card(&test_tools, &dry_run, START_TIME).unwrap();
    start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap();

    let (_, written) = read_written_handoff(&test_tools);
    assert_eq!(printed.join("\n") + "\n", written);
}

/// The worker's model is the one the routing script prints for the
/// role's job kind, and `--model` wins without asking the script. A
/// plan written on the other role's model, or a model the user
/// named and did not get, costs a whole session.
#[test]
fn run_start_routes_model_unless_given() {
    struct Case {
        name: &'static str,
        role: Role,
        model: Option<&'static str>,
        calls: Vec<Vec<&'static str>>,
        started_on: &'static str,
    }
    let cases = [
        Case {
            name: "impl",
            role: Role::Impl,
            model: None,
            calls: vec![vec!["orchestrator", "--start", "opencode-cli"]],
            started_on: ROUTED_MODEL,
        },
        Case {
            name: "plan",
            role: Role::Plan,
            model: None,
            calls: vec![vec!["plan-write", "--start", "opencode-cli"]],
            started_on: ROUTED_MODEL,
        },
        Case {
            name: "given-model",
            role: Role::Impl,
            model: Some("other/model#low"),
            calls: vec![],
            started_on: "other/model#low",
        },
    ];

    for case in cases {
        let test_tools = make_start_tools();
        let options = StartOptions {
            model: case.model.map(str::to_owned),
            ..make_options(case.role)
        };

        start_card(&test_tools, &options, START_TIME).unwrap();

        let calls = read_script_calls(&test_tools.path().join("route"));
        assert_eq!(calls, case.calls, "{}", case.name);
        let started = test_tools.herdr.started.borrow();
        let model_args = ["--model", case.started_on];
        assert_eq!(started[0].args[..2], model_args, "{}", case.name);
    }
}

/// The run's log names `start` as what started the worker. A count of
/// the run's log can then tell these starts from `hub launch` ones.
#[test]
fn run_start_records_start_as_source() {
    let test_tools = make_start_tools();

    start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events[0]["event"], "worker_added");
    assert_eq!(events[0]["source"], "start");
}

/// The worker opens in the folder its project's row names. A worker
/// in another folder changes the wrong repository.
#[test]
fn run_start_opens_worker_in_repo() {
    let test_tools = make_start_tools();

    start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap();

    let created = test_tools.herdr.created_workspaces.borrow();
    assert_eq!(created[0].cwd, Path::new(REPO));
}

/// The worker is named after its card and role, as `demo-1-impl`. A
/// card key at the start of the name makes it that card's worker, so
/// a worker under another name is tied to no card.
#[test]
fn run_start_names_worker_after_card_role() {
    let test_tools = make_start_tools();

    start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap();

    let started = test_tools.herdr.started.borrow();
    assert_eq!(started[0].name, "demo-1-impl");
}

/// A row whose `repo` is not an absolute path, or is no folder, fails
/// the start before anything changes. The user writes the row by hand,
/// and a start with such a path would move the card to active and
/// leave its worker in no folder.
#[test]
fn run_start_rejects_unusable_repo() {
    struct Case {
        name: &'static str,
        repo: &'static str,
        /// `FILE` stands for the path of the projects file.
        line: &'static str,
    }
    let cases = [
        Case {
            name: "not-absolute",
            repo: "~/demo",
            line: "FILE: [project.Demo] repo must be an absolute path",
        },
        Case {
            name: "not-a-folder",
            repo: "/no/such/folder",
            line: "FILE: [project.Demo] repo /no/such/folder is not a folder",
        },
    ];

    for case in cases {
        let test_tools = make_start_tools();
        write_project_row(&test_tools, case.repo);

        let error = start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap_err();

        let file = test_tools.projects_file.display().to_string();
        let line = case.line.replace("FILE", &file);
        assert_eq!(error.to_string(), line, "{}", case.name);
        assert_eq!(error.exit_code(), 1, "{}", case.name);
        let handoffs = test_tools.state_folder().join("handoffs");
        assert!(!handoffs.exists(), "{}: wrote a handoff", case.name);
        assert_board_unchanged(&test_tools, case.name);
    }
}

/// A start never replaces a file at its handoff's path. A handoff
/// written by hand can have the same name, and it holds results kept
/// nowhere else.
#[test]
fn run_start_refuses_to_replace_handoff() {
    let test_tools = make_start_tools();
    let handoff = build_handoff_path(&test_tools);
    fs::create_dir_all(handoff.parent().unwrap()).unwrap();
    fs::write(&handoff, "A handoff written by hand.\n").unwrap();

    let error = start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap_err();

    let path = handoff.display();
    let line = format!("DEMO-1 handoff exists: move {path} away or start with hub launch");
    assert_eq!(error.to_string(), line);
    assert_eq!(error.exit_code(), 3);
    let kept = fs::read_to_string(&handoff).unwrap();
    assert_eq!(kept, "A handoff written by hand.\n");
    assert_board_unchanged(&test_tools, "handoff-exists");
}

/// A start that `launch` refuses before the card moves leaves its
/// handoff, and the next start of the card goes on from that file. A
/// rerun refused for its own file would leave the hub no way to start
/// the card once the cause is gone.
#[test]
fn run_start_reruns_after_refused_launch() {
    let test_tools = make_start_tools();
    let refusal = make_refusal(HerdrCode::Other(String::new()));
    test_tools.herdr.fail_next("list_agents", refusal);
    let options = make_options(Role::Impl);

    start_card(&test_tools, &options, START_TIME).unwrap_err();
    let (_, written) = read_written_handoff(&test_tools);
    start_card(&test_tools, &options, START_TIME).unwrap();

    let started = test_tools.herdr.started.borrow();
    assert_eq!(started.len(), 1);
    let (_, kept) = read_written_handoff(&test_tools);
    assert_eq!(kept, written);
}

/// A start that fails after the card moved names the handoff and the
/// model in its error. The card is no longer todo then, so no second
/// start can print them, and the hub needs both to start the worker
/// with `hub launch`.
#[test]
fn run_start_error_names_handoff_and_model() {
    let test_tools = make_start_tools();
    let refusal = make_refusal(HerdrCode::Other(String::new()));
    test_tools.herdr.fail_next("start_agent", refusal);

    let error = start_card(&test_tools, &make_options(Role::Impl), START_TIME).unwrap_err();

    let path = build_handoff_path(&test_tools);
    let path = path.display();
    let done = format!("wrote {path} for {ROUTED_MODEL}, moved DEMO-1 to active, but ");
    let line = error.to_string();
    assert!(line.starts_with(&done), "got {line}");
}

/// On the board, s only reads the model a start would use, and the
/// user confirms with Enter later. A read that moved the card, wrote
/// its handoff or opened a worker would start a card on a key the
/// user pressed to look.
#[test]
fn read_start_model_starts_nothing() {
    let test_tools = make_start_tools();
    let runs = [test_tools.run_path()];
    let key = "DEMO-1".parse().unwrap();

    let plan = read_start_model(&test_tools.tools(), &TimeZone::UTC, &runs, &key).unwrap();

    assert_eq!(plan.model, ROUTED_MODEL);
    let handoffs = test_tools.state_folder().join("handoffs");
    assert!(!handoffs.exists());
    assert_board_unchanged(&test_tools, "board-s");
}

/// During an auto run the user's hub and the auto hub both run, and
/// the board lists both runs. A start from the board must go to the
/// user's hub, and with only auto runs it must say so and ask the
/// routing script nothing. A worker started in an auto run reports to
/// a hub the user is not watching.
#[test]
fn read_start_model_skips_auto_runs() {
    let test_tools = make_start_tools();
    let own_run = test_tools.run_path();
    let auto_run = test_tools.path().join("auto-run");
    fs::create_dir(&auto_run).unwrap();
    fs::write(auto_run.join("approved.md"), "# Auto run 7\n").unwrap();
    let both_runs = [auto_run.clone(), own_run.clone()];
    let key = "DEMO-1".parse().unwrap();
    let tools = test_tools.tools();
    let route = test_tools.path().join("route");

    let only_auto = read_start_model(&tools, &TimeZone::UTC, &[auto_run], &key);
    let calls_after_only_auto = read_script_calls(&route);
    let plan = read_start_model(&tools, &TimeZone::UTC, &both_runs, &key).unwrap();

    assert_eq!(
        only_auto.unwrap_err(),
        "only auto runs running; use hub start --run DIR"
    );
    assert!(calls_after_only_auto.is_empty());
    assert_eq!(plan.run, own_run);
}

/// Enter on the board's start dialog starts the card on the model the
/// dialog showed. A dry run there leaves the card in todo, and a model
/// routed again can differ from the one the user confirmed.
#[test]
fn start_confirmed_card_starts_on_shown_model() {
    let test_tools = make_start_tools();
    let run = test_tools.run_path();
    let key = "DEMO-1".parse().unwrap();
    let shown_model = "other/model#low".to_owned();

    let lines = start_confirmed_card(&test_tools.tools(), &TimeZone::UTC, &run, &key, shown_model);

    let started = test_tools.herdr.started.borrow();
    assert_eq!(started.len(), 1, "got {lines:?}");
    assert_eq!(started[0].args[..2], ["--model", "other/model#low"]);
    let calls = read_script_calls(&test_tools.path().join("route"));
    assert!(calls.is_empty());
}
