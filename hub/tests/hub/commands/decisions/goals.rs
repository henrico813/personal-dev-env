//! Tests of `hub goals`, `hub goals add` and `remove`.

use std::fs;
use std::path::{Path, PathBuf};

use hub::decisions::goals::{GoalChange, run_goal_change, run_goals};
use hub::shared::HubError;
use serde_json::Value;

use crate::commands::decisions::write_fake_request;
use crate::common::{TestTools, make_time};

/// The time each ask is made at.
const NOW: &str = "2026-11-24T10:00:00+00:00[UTC]";

/// Doubles whose projects file is where the stand-in `request` makes
/// `hub approval` read it, `.config/pde/hub-projects.toml` under the test
/// folder. Returns the doubles and the path of the note `DESIGN-Demo.md`,
/// which exists.
fn make_goals_tools() -> (TestTools, PathBuf) {
    let mut test_tools = TestTools::new();
    let config = test_tools.path().join(".config/pde");
    fs::create_dir_all(&config).unwrap();
    test_tools.projects_file = config.join("hub-projects.toml");
    let note = test_tools.path().join("DESIGN-Demo.md");
    fs::write(&note, "# Demo\n").unwrap();
    (test_tools, note)
}

/// Writes a projects file with the row `Demo`, whose goals are `goals`,
/// and the row `Homelab`, which has none.
fn write_projects(test_tools: &TestTools, goals: &[&Path]) {
    let listed: Vec<String> = goals
        .iter()
        .map(|goal| format!("\"{}\"", goal.display()))
        .collect();
    let text = format!(
        "[project.Demo]\nrepo = \"/srv/demo\"\ngoals = [{}]\n\n\
         [project.Homelab]\nrepo = \"/srv/homelab\"\n",
        listed.join(", ")
    );
    fs::write(&test_tools.projects_file, text).unwrap();
}

/// Reads a file the stand-in `request` saved in the state folder, where
/// `hub goals` starts it.
fn read_request_file(test_tools: &TestTools, name: &str) -> String {
    fs::read_to_string(test_tools.tools().state_folder.join(name)).unwrap()
}

/// Runs one goals change at `NOW` with the stand-in `request`.
fn change_goal(test_tools: &TestTools, change: &GoalChange) -> Result<Vec<String>, HubError> {
    let program = test_tools.path().join("request");
    let outcome = run_goal_change(
        &test_tools.tools(),
        change,
        false,
        &program,
        &make_time(NOW),
    )?;
    Ok(outcome.lines)
}

/// Every project should list goals, so the list must name each one with
/// none, or the user never learns that groom skips it.
#[test]
fn goals_lists_numbered_goals_and_goalless_projects() {
    let (test_tools, note) = make_goals_tools();
    write_projects(
        &test_tools,
        &[&note, Path::new("/srv/notes/ROADMAP-Demo.md")],
    );

    let outcome = run_goals(&test_tools.tools()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "Demo: 2 goals",
            "  1 DESIGN-Demo",
            "  2 ROADMAP-Demo",
            "Homelab: no goals",
        ]
    );
}

/// A goal may change only after the user's yes. Until the answer comes,
/// the file stays as it was, and the ask names the note the user reads.
#[test]
fn goal_add_asks_user_before_changing_file() {
    let (test_tools, note) = make_goals_tools();
    write_fake_request(&test_tools);
    write_projects(&test_tools, &[]);
    let before = fs::read_to_string(&test_tools.projects_file).unwrap();
    let change = GoalChange::Add {
        project: "Demo".to_owned(),
        goal: note.clone(),
    };

    let result = change_goal(&test_tools, &change);

    assert!(matches!(result, Err(HubError::Exited { code: 3, .. })));
    let after = fs::read_to_string(&test_tools.projects_file).unwrap();
    assert_eq!(after, before);
    assert_eq!(
        read_request_file(&test_tools, "args.txt"),
        "hub-goals add-goal\n"
    );
    let prepared: Value =
        serde_json::from_str(&read_request_file(&test_tools, "prepared.json")).unwrap();
    assert_eq!(prepared["card"]["subject"], "DESIGN-Demo");
    assert_eq!(prepared["card"]["target"], "Demo");
    assert_eq!(prepared["payload"]["goal"], note.to_str().unwrap());
}

/// A remove must ask about the goal its number names, or the user
/// approves removing a goal they did not mean. After a yes, the command
/// prints what `hub approval run` wrote, so the agent can tell the user.
#[test]
fn goal_remove_asks_numbered_goal_prints_result() {
    let (test_tools, note) = make_goals_tools();
    write_fake_request(&test_tools);
    let roadmap = test_tools.path().join("ROADMAP-Demo.md");
    fs::write(&roadmap, "# Roadmap\n").unwrap();
    write_projects(&test_tools, &[&note, &roadmap]);
    fs::write(test_tools.path().join("request-exit"), "0").unwrap();
    let written = "goals of Demo: removed ROADMAP-Demo";
    fs::write(test_tools.path().join("request-output"), written).unwrap();
    let change = GoalChange::Remove {
        project: "Demo".to_owned(),
        number: 2,
    };

    let lines = change_goal(&test_tools, &change).unwrap();

    assert_eq!(lines, [written]);
    assert_eq!(
        read_request_file(&test_tools, "args.txt"),
        "hub-goals remove-goal\n"
    );
    let prepared: Value =
        serde_json::from_str(&read_request_file(&test_tools, "prepared.json")).unwrap();
    assert_eq!(prepared["payload"]["goal"], roadmap.to_str().unwrap());
}

/// A change the approval step would refuse must not reach the user, and
/// the agent must learn what to fix.
#[test]
fn goal_change_refuses_bad_change_without_asking() {
    let (test_tools, note) = make_goals_tools();
    write_fake_request(&test_tools);
    write_projects(&test_tools, &[&note]);
    let add = |project: &str, goal: &Path| GoalChange::Add {
        project: project.to_owned(),
        goal: goal.to_owned(),
    };
    let cases = [
        (
            add("Demo", Path::new("/srv/notes/missing.md")),
            "is not a file",
        ),
        (add("Nowhere", &note), "has no project Nowhere"),
        (
            GoalChange::Remove {
                project: "Demo".to_owned(),
                number: 2,
            },
            "Demo has no goal 2",
        ),
    ];

    for (change, reason) in cases {
        let result = change_goal(&test_tools, &change);

        let Err(HubError::Usage(message)) = result else {
            panic!("{reason}: not refused");
        };
        assert!(message.contains(reason), "{message}");
        let state_folder = test_tools.tools().state_folder.to_owned();
        assert!(!state_folder.join("args.txt").exists(), "{reason}");
    }
}
