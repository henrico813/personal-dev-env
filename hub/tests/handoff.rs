mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hub::commands::handoff::{HandoffRequest, Harness, run_adopt, run_handoff};
use hub::external::herdr::{Agent, AgentKind, AgentStatus, HerdrCode};
use hub::shared::HubError;
use serde_json::json;

use common::{
    OpenCodeRow, TestTools, approve_rules, make_agent, make_refusal, make_time, make_time_1830,
    make_workspaces, read_events, write_opencode_db,
};

/// The model the newest approved `rules.md` line names.
const MODEL: &str = "claude-code/claude-opus-5-5#medium";

/// The Pi model `prepare_regent_hub` adds to `rules.md`. Its level is
/// the first reply's level in the `zero-last-reply` sample.
const REGENT_MODEL: &str = "claude-bridge/claude-sonnet-5-5#low";

/// A hub `kanban-hub` in pane `w1:kanban-hub` and tab `w1:t1` with
/// session `ses_old`, the next hub `kanban-hub-2` with session
/// `ses_new`, a `rules.md` whose last model is `MODEL`, and the next
/// hub's handoff file, whose path it returns.
fn make_handoff_tools() -> (TestTools, PathBuf) {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        Agent {
            tab_id: "w1:t1".to_owned(),
            session_id: Some("ses_old".to_owned()),
            ..make_agent("kanban-hub", AgentStatus::Working)
        },
        Agent {
            session_id: Some("ses_new".to_owned()),
            ..make_agent("kanban-hub-2", AgentStatus::Working)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub".to_owned());
    let old_rule = "- old: start hubs with --model 'claude-code/old'.";
    let new_rule = format!("- new: start hubs with `--model '{MODEL}'`.");
    fs::write(
        test_tools.run_path().join("rules.md"),
        format!("{old_rule}\n{new_rule}\n"),
    )
    .unwrap();
    approve_rules(&test_tools.run_path(), &[old_rule, &new_rule]);
    let handoff = test_tools.path().join("hub-2.md");
    fs::write(&handoff, "# Handoff: run the hub\n").unwrap();
    (test_tools, handoff)
}

/// An OpenCode database where `ses_new`'s first reply ran at `effort`
/// and a later one at `xhigh`, as when the user switches effort later.
fn write_first_reply(test_tools: &TestTools, effort: &str) {
    write_opencode_db(
        &test_tools.build_opencode_path(),
        &[
            OpenCodeRow {
                session: "ses_new",
                kind: "assistant",
                updated_ms: 1,
                data: json!({"model": {"id": "claude-opus-5-5", "variant": effort}}),
            },
            OpenCodeRow {
                session: "ses_new",
                kind: "assistant",
                updated_ms: 2,
                data: json!({"model": {"id": "claude-opus-5-5", "variant": "xhigh"}}),
            },
        ],
    );
}

/// Makes `make_handoff_tools`'s run ready for a regent hub. `rules.md`
/// gains a `--regent-model` line naming `REGENT_MODEL`, the stand-in
/// `regent` prints two Pi arguments, the stand-in `pi` lists the one
/// model of `listed_row`, and `kanban-hub-2` runs the `zero-last-reply` sample.
fn prepare_regent_hub(test_tools: &mut TestTools, listed_row: &str) {
    let rules = test_tools.run_path().join("rules.md");
    let mut text = fs::read_to_string(&rules).unwrap();
    let regent_rule = format!("- regent: `--regent-model '{REGENT_MODEL}'`.");
    text.push_str(&format!("{regent_rule}\n"));
    fs::write(&rules, text).unwrap();
    approve_rules(&test_tools.run_path(), &[&regent_rule]);
    test_tools.write_script("regent", "-e\n/x/regent.ts\n", "", 0);
    let table = format!("provider       model              context\n{listed_row}\n");
    test_tools.write_script("pi", &table, "", 0);
    let session =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/pi/zero-last-reply.jsonl");
    test_tools.herdr.agents[1].session_id = Some(session.display().to_string());
}

/// Runs `hub handoff kanban-hub-2 HANDOFF` without waiting between
/// checks.
fn run_next_hub(test_tools: &TestTools, handoff: &Path) -> Result<Vec<String>, HubError> {
    run_next_hub_in(test_tools, handoff, None)
}

/// Runs `hub handoff kanban-hub-2 HANDOFF --harness HARNESS`, or with
/// no `--harness` for `None`, without waiting between checks.
fn run_next_hub_in(
    test_tools: &TestTools,
    handoff: &Path,
    harness: Option<Harness>,
) -> Result<Vec<String>, HubError> {
    let request = HandoffRequest {
        name: "kanban-hub-2".parse().unwrap(),
        handoff: handoff.to_owned(),
        harness,
        cwd: test_tools.path().to_owned(),
    };
    run_handoff(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time("2026-11-11T22:14:00+00:00[UTC]"),
        Duration::ZERO,
    )
    .map(|outcome| outcome.lines)
}

/// Runs `hub adopt NAME`.
fn adopt_session(test_tools: &TestTools, name: &str) -> Result<Vec<String>, HubError> {
    run_adopt(
        &test_tools.tools(),
        &test_tools.run(),
        &name.parse().unwrap(),
        &make_time("2026-11-11T22:14:00+00:00[UTC]"),
    )
    .map(|outcome| outcome.lines)
}

/// A hub once told the user its next hub ran at medium effort when it
/// ran at the default, because nothing passed or checked the effort.
/// The next hub starts on the newest rules model, and the printed
/// effort is the first reply's, not a later switch.
#[test]
fn run_handoff_reports_effort_of_rules_model() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");

    let lines = run_next_hub(&test_tools, &handoff).unwrap();

    assert_eq!(
        lines[0],
        format!("started kanban-hub-2 on {MODEL}; its first reply ran at medium")
    );
    let started = test_tools.herdr.started.borrow();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].args[..2], ["--model", MODEL]);
    assert_eq!(started[0].kind, "opencode");
}

/// A model line the hub wrote by hand must not pick the next hub's
/// model, or a hub could start the next one on a model the user never chose.
#[test]
fn run_handoff_ignores_unapproved_model_line() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");
    let rules = test_tools.run_path().join("rules.md");
    let mut text = fs::read_to_string(&rules).unwrap();
    text.push_str("- start hubs with --model 'claude-code/hand-written'\n");
    fs::write(&rules, text).unwrap();

    let lines = run_next_hub(&test_tools, &handoff).unwrap();

    assert_eq!(
        lines[0],
        format!("started kanban-hub-2 on {MODEL}; its first reply ran at medium")
    );
}

/// Old hub folders hold unapproved rules. Through the marker's date
/// they must still pick the model, or each old hub loses its model
/// at install. `run_next_hub` runs on 2026-11-11, before the date.
#[test]
fn run_handoff_uses_unapproved_line_while_marked() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");
    let folder = test_tools.run_path();
    let rule = format!("- start hubs with --model '{MODEL}'");
    fs::write(folder.join("rules.md"), format!("{rule}\n")).unwrap();
    fs::write(
        folder.join("rules-adopt-pending"),
        json!({"until": "2026-11-20"}).to_string(),
    )
    .unwrap();

    run_next_hub(&test_tools, &handoff).unwrap();

    let started = test_tools.herdr.started.borrow();
    assert_eq!(started[0].args[..2], ["--model", MODEL]);
}

/// A hand-written `--regent-model` line must pick no model, and the
/// error must send the hub to import it, not to edit `rules.md`.
#[test]
fn run_handoff_says_import_for_unapproved_line() {
    let (test_tools, handoff) = make_handoff_tools();
    let rules = test_tools.run_path().join("rules.md");
    fs::write(&rules, format!("- `--regent-model '{REGENT_MODEL}'`\n")).unwrap();

    let error = run_next_hub_in(&test_tools, &handoff, Some(Harness::Regent)).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "{} has a --regent-model '...' line the user has not approved; run hub rules import",
            rules.display()
        )
    );
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
}

/// The next hub's session title is its name and then its handoff's
/// heading. The user looks for a hub by the name Herdr shows, such as
/// `kanban-hub-2`, and a title made from the first prompt does not
/// hold it.
#[test]
fn run_handoff_titles_next_hub() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");

    run_next_hub(&test_tools, &handoff).unwrap();

    assert_eq!(
        test_tools.herdr.started.borrow()[0].args,
        [
            "--model",
            MODEL,
            "--title",
            "kanban-hub-2 run the hub",
            "--auto"
        ]
    );
}

/// A regent hub gets the same title, which Pi takes as `--name`. A hub
/// the user moved to regent must be as easy to find as one in
/// OpenCode.
#[test]
fn run_handoff_titles_regent_hub() {
    let (mut test_tools, handoff) = make_handoff_tools();
    prepare_regent_hub(&mut test_tools, "claude-bridge  claude-sonnet-5-5  200K");

    run_next_hub_in(&test_tools, &handoff, Some(Harness::Regent)).unwrap();

    assert_eq!(
        test_tools.herdr.started.borrow()[0].args[6..],
        ["--name", "kanban-hub-2 run the hub"]
    );
}

/// A regent hub runs Pi with the launcher's arguments, then the model
/// and level of the `--regent-model` line. Herdr must start kind `pi`,
/// or nothing reads the new hub's session, and the line and the event
/// must name the program the hub now runs in.
#[test]
fn run_handoff_starts_regent_on_regent_model() {
    let (mut test_tools, handoff) = make_handoff_tools();
    prepare_regent_hub(&mut test_tools, "claude-bridge  claude-sonnet-5-5  200K");

    let lines = run_next_hub_in(&test_tools, &handoff, Some(Harness::Regent)).unwrap();

    assert_eq!(
        lines[0],
        format!("started kanban-hub-2 in regent on {REGENT_MODEL}; its first reply ran at low")
    );
    let started = test_tools.herdr.started.borrow();
    assert_eq!(started[0].kind, "pi");
    assert_eq!(
        started[0].args[..6],
        [
            "-e",
            "/x/regent.ts",
            "--model",
            "claude-bridge/claude-sonnet-5-5",
            "--thinking",
            "low",
        ]
    );
    assert_eq!(read_events(&test_tools.run_path())[0]["new_program"], "pi");
}

/// Without `--harness`, the next hub runs in the old hub's program, so
/// a hub the user moved to regent stays there across handoffs. Herdr
/// reports a starting pane's kind as unknown, and then the old hub's
/// Pi session ID must still keep it in regent.
#[test]
fn run_handoff_keeps_pi_hub_in_regent() {
    let cases = [
        ("pi-kind", AgentKind::Pi, "ses_old"),
        (
            "unknown-kind",
            AgentKind::Other("unknown".to_owned()),
            "/x/old-hub.jsonl",
        ),
    ];

    for (case_name, kind, old_session) in cases {
        let (mut test_tools, handoff) = make_handoff_tools();
        prepare_regent_hub(&mut test_tools, "claude-bridge  claude-sonnet-5-5  200K");
        test_tools.herdr.agents[0].kind = kind;
        test_tools.herdr.agents[0].session_id = Some(old_session.to_owned());

        run_next_hub(&test_tools, &handoff).unwrap();

        assert_eq!(
            test_tools.herdr.started.borrow()[0].kind,
            "pi",
            "{case_name}"
        );
    }
}

/// A model Pi does not list would start a hub that fails at its first
/// reply. The handoff must refuse it with the fix and exit 3, as work
/// not done, before any tab opens or any handoff is recorded.
#[test]
fn run_handoff_refuses_unlisted_model_before_start() {
    let (mut test_tools, handoff) = make_handoff_tools();
    prepare_regent_hub(&mut test_tools, "claude-bridge  claude-haiku-5-5  200K");

    let error = run_next_hub_in(&test_tools, &handoff, Some(Harness::Regent)).unwrap_err();

    assert_eq!(
        error.to_string(),
        "pi does not list the model claude-bridge/claude-sonnet-5-5; \
         run hub rules add with a --regent-model rule that names a model pi lists"
    );
    assert_eq!(error.exit_code(), 3);
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
    assert!(read_events(&test_tools.run_path()).is_empty());
}

/// When the regent copy or the bridge is missing, `regent` exits 3.
/// The handoff must pass on regent's fix and exit 3, as work not done,
/// not 1 as a failed tool, and open no tab.
#[test]
fn run_handoff_refuses_missing_regent_file() {
    let (mut test_tools, handoff) = make_handoff_tools();
    prepare_regent_hub(&mut test_tools, "claude-bridge  claude-sonnet-5-5  200K");
    let missing = "regent: /x/regent.ts is missing; run pde-installer install";
    test_tools.write_script("regent", "", missing, 3);

    let error = run_next_hub_in(&test_tools, &handoff, Some(Harness::Regent)).unwrap_err();

    assert_eq!(error.to_string(), missing);
    assert_eq!(error.exit_code(), 3);
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
}

/// Any other `regent` failure, such as a missing Herdr hook, is a
/// failed tool that exits 1, so the hub reports it and does not tell
/// the user to install. No tab may open either way.
#[test]
fn run_handoff_fails_on_missing_herdr_hook() {
    let (mut test_tools, handoff) = make_handoff_tools();
    prepare_regent_hub(&mut test_tools, "claude-bridge  claude-sonnet-5-5  200K");
    let hook = "regent: Herdr's Pi hook is missing; run herdr integration install pi";
    test_tools.write_script("regent", "", hook, 1);

    let error = run_next_hub_in(&test_tools, &handoff, Some(Harness::Regent)).unwrap_err();

    assert!(matches!(error, HubError::Program(_)));
    assert!(error.to_string().contains(hook));
    assert_eq!(error.exit_code(), 1);
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
}

/// Every new hub reads all live rules, so past the limit the hub
/// that hands off is told to prune. The handoff itself still
/// succeeds, since the next hub already runs. The 42 rules are the
/// two model lines plus 40.
#[test]
fn run_handoff_warns_past_live_rule_limit() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");
    let rules = test_tools.run_path().join("rules.md");
    let mut text = fs::read_to_string(&rules).unwrap();
    text.push_str(&"- a rule the user gave\n".repeat(40));
    fs::write(&rules, text).unwrap();
    approve_rules(&test_tools.run_path(), &["- a rule the user gave"]);

    let lines = run_next_hub(&test_tools, &handoff).unwrap();

    assert_eq!(
        lines.last().unwrap(),
        "warning: 42 live rules, over 40; run hub rules prune and ask the user which to end"
    );
}

/// The limit counts live rules only. Rules with no approval are not
/// live, so counting them would tell the hub to prune rules that no
/// hub reads. The 40 live rules are the two model lines plus 38.
#[test]
fn run_handoff_leaves_unapproved_out_of_limit() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");
    let rules = test_tools.run_path().join("rules.md");
    let mut text = fs::read_to_string(&rules).unwrap();
    text.push_str(&"- a rule the user gave\n".repeat(38));
    text.push_str(&"- a rule the hub wrote\n".repeat(3));
    fs::write(&rules, text).unwrap();
    approve_rules(&test_tools.run_path(), &["- a rule the user gave"]);

    let lines = run_next_hub(&test_tools, &handoff).unwrap();

    assert!(
        lines.iter().all(|line| !line.contains("live rules, over")),
        "{lines:?}"
    );
}

/// The next hub runs `hub` commands without `--run`, which works only
/// when its pane has `HUB_RUN`. The agent must start in the new tab,
/// in the old hub's workspace.
#[test]
fn run_handoff_gives_new_tab_run_folder() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");

    run_next_hub(&test_tools, &handoff).unwrap();

    let created_tabs = test_tools.herdr.created_tabs.borrow();
    let (workspace_id, place) = &created_tabs[0];
    assert_eq!(workspace_id, "w1");
    assert_eq!(place.label, "kanban-hub-2");
    let run_path = test_tools.run().path().display().to_string();
    assert_eq!(place.env, [("HUB_RUN".to_owned(), run_path)]);
    assert_eq!(
        test_tools.herdr.started.borrow()[0].pane_id,
        "w1:p-kanban-hub-2"
    );
}

/// Every hub that hands off gets a session review handoff, used when
/// reviews are on. The reviewer finds the old hub by its session ID,
/// and the next hub learns from its own handoff, the one its only
/// prompt names, which reviewer starts and from which file.
#[test]
fn run_handoff_tells_next_hub_review_steps() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");

    run_next_hub(&test_tools, &handoff).unwrap();

    let reviews: Vec<PathBuf> = fs::read_dir(test_tools.state_folder().join("handoffs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(reviews.len(), 1);
    assert!(
        reviews[0]
            .to_string_lossy()
            .ends_with("20261111-kanban-hub-review.md")
    );
    assert!(
        fs::read_to_string(&reviews[0])
            .unwrap()
            .contains("--session ses_old")
    );
    let next_handoff = fs::read_to_string(&handoff).unwrap();
    assert!(next_handoff.starts_with("# Handoff: run the hub\n"));
    assert!(next_handoff.contains("review-kanban-hub"));
    assert!(next_handoff.contains(&reviews[0].display().to_string()));
    let prompts = test_tools.herdr.prompts.borrow();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].1.contains(&handoff.display().to_string()));
}

/// session-review reads a Pi session through `hub transcript`, so a
/// hub that ran in Pi gets a review like any other. Its reviewer
/// finds the session by its file path and program, since a later
/// program's IDs may have no shape of their own.
#[test]
fn run_handoff_writes_review_of_pi_hub() {
    let (mut test_tools, handoff) = make_handoff_tools();
    prepare_regent_hub(&mut test_tools, "claude-bridge  claude-sonnet-5-5  200K");
    test_tools.herdr.agents[0].kind = AgentKind::Pi;
    test_tools.herdr.agents[0].session_id = Some("/x/old-hub.jsonl".to_owned());

    let lines = run_next_hub(&test_tools, &handoff).unwrap();

    let review = read_events(&test_tools.run_path())[0]["review"].clone();
    let review = review.as_str().unwrap();
    assert_eq!(lines[1], format!("review handoff {review}"));
    assert!(
        fs::read_to_string(review)
            .unwrap()
            .contains("--session /x/old-hub.jsonl --program pi")
    );
    let next_handoff = fs::read_to_string(&handoff).unwrap();
    assert!(next_handoff.contains("--start-reviews"));
}

/// hub reads no Claude Code session, so a reviewer of a hub that ran
/// there would have nothing to read. The handoff says so and saves no
/// review, so `hub next --start-reviews` starts none.
#[test]
fn run_handoff_skips_review_of_unreadable_hub() {
    let (mut test_tools, handoff) = make_handoff_tools();
    test_tools.herdr.agents[0].kind = AgentKind::Claude;
    test_tools.herdr.agents[0].session_id = Some("0a1b2c3d-claude".to_owned());
    write_first_reply(&test_tools, "medium");

    let lines = run_next_hub(&test_tools, &handoff).unwrap();

    assert_eq!(
        lines[1],
        "no session review: hub cannot read this hub's session"
    );
    assert_eq!(
        read_events(&test_tools.run_path())[0]["review"],
        serde_json::Value::Null
    );
    let next_handoff = fs::read_to_string(&handoff).unwrap();
    assert!(!next_handoff.contains("--start-reviews"));
}

/// Removes one input `hub handoff` needs before it starts a hub.
type InputDropper = fn(&mut TestTools, &Path);

/// The next hub's handoff file is gone.
fn drop_handoff_file(_test_tools: &mut TestTools, handoff: &Path) {
    fs::remove_file(handoff).unwrap();
}

/// The `rules.md` that names the model to start on is gone.
fn drop_rules_file(test_tools: &mut TestTools, _handoff: &Path) {
    fs::remove_file(test_tools.run_path().join("rules.md")).unwrap();
}

/// The hub sits outside Herdr, with no own pane.
fn drop_own_pane(test_tools: &mut TestTools, _handoff: &Path) {
    test_tools.own_pane = None;
}

/// Herdr gives the hub's pane no name, as after its OpenCode restarts.
fn drop_hub_name(test_tools: &mut TestTools, _handoff: &Path) {
    test_tools.herdr.agents[0].name = String::new();
}

/// The hub runs in Pi, and `rules.md` has no `--regent-model` line.
fn drop_regent_model(test_tools: &mut TestTools, _handoff: &Path) {
    test_tools.herdr.agents[0].kind = AgentKind::Pi;
}

/// The hub runs in Pi, and its approved `--regent-model` line has no level.
fn drop_regent_level(test_tools: &mut TestTools, _handoff: &Path) {
    test_tools.herdr.agents[0].kind = AgentKind::Pi;
    let rule = "- `--regent-model 'claude-bridge/claude-sonnet-5-5'`";
    fs::write(test_tools.run_path().join("rules.md"), format!("{rule}\n")).unwrap();
    approve_rules(&test_tools.run_path(), &[rule]);
}

/// Appending to a missing handoff would create it, and the next hub
/// would start with none of the run's state. A run folder without
/// `rules.md` names no model to start the next hub on. A hub pane with
/// no name would record a handoff from an empty hub name. A Pi hub
/// with no `--regent-model` line has no model to start on, and one
/// with no level would fail the effort check after the start. Stopping
/// before any Herdr change leaves no tab to clean up.
#[test]
fn run_handoff_stops_before_starting_without_input() {
    let cases: [(&str, InputDropper); 6] = [
        ("handoff", drop_handoff_file),
        ("rules", drop_rules_file),
        ("own-pane", drop_own_pane),
        ("unnamed-hub-pane", drop_hub_name),
        ("regent-model", drop_regent_model),
        ("regent-level", drop_regent_level),
    ];

    for (case_name, drop_input) in cases {
        let (mut test_tools, handoff) = make_handoff_tools();
        drop_input(&mut test_tools, &handoff);

        let error = run_next_hub(&test_tools, &handoff).unwrap_err();

        assert!(
            matches!(error, HubError::NotDone(_)),
            "{case_name}: {error:?}"
        );
        assert!(
            test_tools.herdr.created_tabs.borrow().is_empty(),
            "{case_name}"
        );
    }
}

/// Without the word "started", the hub would read a plain Herdr error
/// and run the command again, which opens a second hub and adds the
/// old hub's steps to the handoff twice.
#[test]
fn run_handoff_says_started_when_prompt_fails() {
    let (test_tools, handoff) = make_handoff_tools();
    test_tools
        .herdr
        .fail_next("prompt", make_refusal(HerdrCode::Other(String::new())));

    let error = run_next_hub(&test_tools, &handoff).unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(message, "started kanban-hub-2, but Herdr said no");
}

/// Herdr once called a slow first prompt a failure, and the next hub
/// stayed out of the phone's "go to" list until someone ran
/// `hub gather`. The new hub is tagged even when its prompt fails.
#[test]
fn run_handoff_tags_hub_when_prompt_fails() {
    let (test_tools, handoff) = make_handoff_tools();
    test_tools
        .herdr
        .fail_next("prompt", make_refusal(HerdrCode::Other(String::new())));

    run_next_hub(&test_tools, &handoff).unwrap_err();

    let tagged_hubs = test_tools.herdr.tagged_hubs.borrow();
    assert!(
        tagged_hubs
            .iter()
            .any(|(pane_id, _)| pane_id == "w1:kanban-hub-2")
    );
    assert_eq!(test_tools.herdr.agent_filters.get(), 1);
}

/// A hub once said its next hub ran at medium effort when it ran at
/// the default. The hub must not report a handoff it did not check,
/// and the message names both efforts for the user.
#[test]
fn run_handoff_stops_when_reply_effort_differs() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "default");

    let error = run_next_hub(&test_tools, &handoff).unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(
        message,
        "started kanban-hub-2, but it runs at default effort, not medium"
    );
}

/// The tidy pass closes the old hub's tab from the `handoff` event,
/// and `hub next --start-reviews` can then start its review from the
/// event's review file. The event is written once the new tab exists,
/// even when the effort check then fails, so the old hub never stays
/// open forever.
#[test]
fn run_handoff_records_old_hub_and_review() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "default");

    run_next_hub(&test_tools, &handoff).unwrap_err();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "handoff");
    assert_eq!(events[0]["old"], "kanban-hub");
    assert_eq!(events[0]["old_session"], "ses_old");
    assert_eq!(events[0]["tab"], "w1:t1");
    assert_eq!(events[0]["new"], "kanban-hub-2");
    assert!(
        events[0]["review"]
            .as_str()
            .unwrap()
            .ends_with("20261111-kanban-hub-review.md")
    );
}

/// The `handoff` event saves the old hub's program and the one the
/// next hub starts in. Only this event tells the second, since
/// `.recorded-hub.json` holds the newest hub alone.
#[test]
fn run_handoff_records_old_and_new_program() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "default");

    run_next_hub(&test_tools, &handoff).unwrap_err();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events[0]["old_program"], "opencode");
    assert_eq!(events[0]["new_program"], "opencode");
}

/// Two hubs once started without anyone running `hub gather`, and the
/// run's workspace sat at the bottom of the sidebar. A handoff puts the
/// hubs' workspace above the workers' and tags the next hub for the
/// "go to" list, with no extra line when that works.
#[test]
fn run_handoff_gathers_hubs_silently() {
    let (mut test_tools, handoff) = make_handoff_tools();
    test_tools.herdr.workspaces = make_workspaces(&["w2", "w1"]);
    write_first_reply(&test_tools, "medium");

    let lines = run_next_hub(&test_tools, &handoff).unwrap();

    assert_eq!(
        *test_tools.herdr.moves.borrow(),
        [(vec!["w1".to_owned()], "w2".to_owned())]
    );
    let tagged_hubs = test_tools.herdr.tagged_hubs.borrow();
    assert!(
        tagged_hubs
            .iter()
            .any(|(pane_id, _)| pane_id == "w1:kanban-hub-2")
    );
    assert_eq!(test_tools.herdr.agent_filters.get(), 1);
    assert_eq!(lines.len(), 2);
}

/// A handoff that reported a sidebar problem as a failure would make
/// the hub run it again and start a second hub. The handoff still
/// reports success, with one line that names the problem.
#[test]
fn run_handoff_warns_when_gather_fails() {
    let (mut test_tools, handoff) = make_handoff_tools();
    test_tools.herdr.workspaces = make_workspaces(&["w2", "w1"]);
    test_tools.herdr.fail_next(
        "move_workspaces",
        make_refusal(HerdrCode::Other(String::new())),
    );
    write_first_reply(&test_tools, "medium");

    let lines = run_next_hub(&test_tools, &handoff).unwrap();

    assert!(lines[0].starts_with("started kanban-hub-2 on "));
    assert_eq!(
        lines[2],
        "could not put the hubs on top: Herdr said no; hub gather tries again"
    );
    assert_eq!(lines.len(), 3);
}

/// A hub started without `hub handoff` leaves the older hub open with
/// no review. Adopting it records the same `handoff` event a handoff
/// writes, so the tidy pass closes the old hub and
/// `hub next --start-reviews` starts its review, which finds the old hub by its session ID.
#[test]
fn run_adopt_records_handoff_with_review() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        Agent {
            session_id: Some("ses_old".to_owned()),
            ..make_agent("kanban-hub-3", AgentStatus::Working)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    adopt_session(&test_tools, "kanban-hub-3").unwrap();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "handoff");
    assert_eq!(events[0]["old"], "kanban-hub-3");
    assert_eq!(events[0]["old_session"], "ses_old");
    assert_eq!(events[0]["tab"], "w1:t-kanban-hub-3");
    assert_eq!(events[0]["new"], "kanban-hub-4");
    let review = events[0]["review"].as_str().unwrap();
    assert!(review.ends_with("20261111-kanban-hub-3-review.md"));
    assert!(
        fs::read_to_string(review)
            .unwrap()
            .contains("--session ses_old")
    );
}

/// The `handoff` event an adopt writes reads each hub's program from
/// the hub's own pane, so the event log names the program each hub
/// ran in, even when Herdr no longer lists the old hub.
#[test]
fn run_adopt_records_old_and_new_program() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        Agent {
            kind: AgentKind::Pi,
            session_id: Some(
                "/tmp/pi/sessions/--tmp-demo--/2026-12-01T10-00-00-000Z_0a1b.jsonl".to_owned(),
            ),
            ..make_agent("kanban-hub-3", AgentStatus::Working)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    adopt_session(&test_tools, "kanban-hub-3").unwrap();

    let events = read_events(&test_tools.run_path());
    assert_eq!(events[0]["old_program"], "pi");
    assert_eq!(events[0]["new_program"], "opencode");
}

/// Adopting the newer hub would make the tidy pass close the newest
/// kanban hub, the one that works the cards now. The command must
/// refuse and record nothing.
#[test]
fn run_adopt_refuses_newer_hub() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-3", AgentStatus::Working),
        Agent {
            session_id: Some("ses_new".to_owned()),
            ..make_agent("kanban-hub-4", AgentStatus::Working)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-3".to_owned());

    let error = adopt_session(&test_tools, "kanban-hub-4").unwrap_err();

    assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
    assert!(read_events(&test_tools.run_path()).is_empty());
}

/// An auto hub hands off to no one, so before, nothing closed it once
/// its run was over. The front hub adopts it, which records the
/// `handoff` event that lets the tidy pass close it. Before its end
/// brief, an idle auto hub may only be between turns, and adopting it
/// would close an auto run still at work.
#[test]
fn run_adopt_needs_auto_hub_end_brief() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        Agent {
            session_id: Some("ses_auto".to_owned()),
            ..make_agent("auto-hub-2", AgentStatus::Idle)
        },
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    let early = adopt_session(&test_tools, "auto-hub-2");
    fs::write(
        test_tools.run_path().join("report-auto-hub-2.1200.read"),
        "done",
    )
    .unwrap();
    adopt_session(&test_tools, "auto-hub-2").unwrap();

    assert!(matches!(early, Err(HubError::NotDone(_))), "{early:?}");
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "handoff");
    assert_eq!(events[0]["old"], "auto-hub-2");
}

/// Adopting an auto hub must record the run folder whose log names it,
/// so `hub clean` can close that run's workspaces. Adopting a kanban
/// hub must record none, or clean would close the user's own tabs.
#[test]
fn run_adopt_records_only_auto_hub_run() {
    let cases = [("auto-hub-2", true), ("kanban-hub-3", false)];

    for (old, records_run) in cases {
        let mut test_tools = TestTools::new();
        test_tools.herdr.agents = vec![
            make_agent("kanban-hub-4", AgentStatus::Working),
            Agent {
                session_id: Some("ses_old".to_owned()),
                ..make_agent(old, AgentStatus::Idle)
            },
        ];
        test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());
        let end_brief = test_tools
            .run_path()
            .join(format!("report-{old}.1200.read"));
        fs::write(end_brief, "done").unwrap();
        let old_run = test_tools.path().join("herdr-hub.old");
        fs::create_dir(&old_run).unwrap();
        let started = json!({"at": "2026-11-11T20:00:00Z", "event": "watch_started", "hub": old});
        fs::write(old_run.join("events.jsonl"), format!("{started}\n")).unwrap();

        adopt_session(&test_tools, old).unwrap();

        let events = read_events(&test_tools.run_path());
        let expected = records_run.then(|| old_run.to_str().unwrap());
        assert_eq!(events[0]["run"].as_str(), expected, "{old}");
    }
}

/// A worker the hub did not start with `hub launch`, such as one the
/// user started by hand, is watched only once the hub adopts it.
/// Adopting it records only the worker. A `handoff` event would make
/// the tidy pass close the worker and start a review of it.
#[test]
fn run_adopt_records_worker_without_handoff() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        make_agent("docs-fix", AgentStatus::Idle),
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    let lines = adopt_session(&test_tools, "docs-fix").unwrap();

    assert_eq!(lines, ["adopted worker docs-fix; hub watch watches it now"]);
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "worker_added");
    assert_eq!(events[0]["name"], "docs-fix");
}

/// A hub `kanban-hub-4` in its own pane that can adopt `kanban-hub-3`,
/// both in workspace `w1`, below a worker's workspace `w2`.
fn make_adopt_tools() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        Agent {
            session_id: Some("ses_old".to_owned()),
            ..make_agent("kanban-hub-3", AgentStatus::Working)
        },
    ];
    test_tools.herdr.workspaces = make_workspaces(&["w2", "w1"]);
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());
    test_tools
}

/// A hub the user started by hand runs `hub adopt` first. Adopting
/// puts the hubs' workspace above the workers', so that hub's sidebar
/// is right without anyone running `hub gather`.
#[test]
fn run_adopt_gathers_hubs_silently() {
    let test_tools = make_adopt_tools();

    let lines = adopt_session(&test_tools, "kanban-hub-3").unwrap();

    assert_eq!(
        *test_tools.herdr.moves.borrow(),
        [(vec!["w1".to_owned()], "w2".to_owned())]
    );
    assert_eq!(lines.len(), 1);
}

/// The adoption is recorded before the gather runs, so a sidebar
/// problem must not read as a failed adoption that the hub retries.
#[test]
fn run_adopt_warns_when_gather_fails() {
    let test_tools = make_adopt_tools();
    test_tools.herdr.fail_next(
        "move_workspaces",
        make_refusal(HerdrCode::Other(String::new())),
    );

    let lines = adopt_session(&test_tools, "kanban-hub-3").unwrap();

    assert!(lines[0].starts_with("adopted kanban-hub-3; "));
    assert_eq!(
        lines[1],
        "could not put the hubs on top: Herdr said no; hub gather tries again"
    );
    assert_eq!(read_events(&test_tools.run_path()).len(), 1);
}

/// A successor reads the away state in its handoff, so it does not
/// rest on the old hub's memory. The time needs its date, since the
/// successor may read the file on a later day.
#[test]
fn run_handoff_writes_away_section_while_away() {
    let (test_tools, handoff) = make_handoff_tools();
    write_first_reply(&test_tools, "medium");
    test_tools.save_away_sample("away.json");
    let request = HandoffRequest {
        name: "kanban-hub-2".parse().unwrap(),
        handoff: handoff.clone(),
        harness: None,
        cwd: test_tools.path().to_owned(),
    };

    run_handoff(
        &test_tools.tools(),
        &test_tools.run(),
        &request,
        &make_time_1830(),
        Duration::ZERO,
    )
    .unwrap();

    let text = fs::read_to_string(&handoff).unwrap();
    let section_start = "\n## The user is away\n\nThe user is away since 2026-12-14 17:51. ";
    assert!(text.contains(section_start), "{text}");
}
