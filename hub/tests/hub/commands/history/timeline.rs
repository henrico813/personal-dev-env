//! Tests of `hub timeline`.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::SystemTime;

use hub::external::cards::{CardKey, CardNote, LogLine, LoggedSession, Stage};
use hub::external::herdr::HerdrError;
use hub::history::card_history::run_timeline;
use hub::shared::HubError;
use jiff::{Timestamp, Zoned};
use serde_json::{Value, json};

use crate::common::{ListedFacts, TempFolder, TestTools, make_time};

/// The clock of every test here, two hours ahead of UTC, so the last
/// 7 days start on local `2026-12-07`. Its offset zone needs no time
/// zone files.
fn make_now() -> Zoned {
    make_time("2026-12-14T18:30:00+02:00[+02:00]")
}

/// A Log line of the day `day`, such as `2026-12-14`.
fn make_log_line(day: &str, text: &str) -> LogLine {
    LogLine {
        day: day.parse().unwrap(),
        text: text.to_owned(),
    }
}

/// Writes the run folder `herdr-hub.<word>` with these lines as its
/// `events.jsonl`.
fn write_run_events(test_tools: &TestTools, word: &str, lines: &[&str]) {
    let run = test_tools.path().join(format!("herdr-hub.{word}"));
    fs::create_dir(&run).unwrap();
    fs::write(run.join("events.jsonl"), lines.join("\n") + "\n").unwrap();
}

/// Sets when the `events.jsonl` of the run `herdr-hub.<word>` last
/// changed, such as `2026-12-06T22:45:00Z`.
fn set_run_changed(test_tools: &TestTools, word: &str, at: &str) {
    let run = test_tools.path().join(format!("herdr-hub.{word}"));
    let at: Timestamp = at.parse().unwrap();
    File::options()
        .write(true)
        .open(run.join("events.jsonl"))
        .unwrap()
        .set_modified(SystemTime::from(at))
        .unwrap();
}

/// Runs `hub timeline DEMO-1` and returns the lines it prints.
fn read_timeline(test_tools: &TestTools, as_json: bool) -> Vec<String> {
    let key: CardKey = "DEMO-1".parse().unwrap();
    run_timeline(&test_tools.tools(), &key, as_json, &make_now())
        .unwrap()
        .lines
}

/// The user reads the timeline top to bottom to learn what happened to
/// a card. Events left in file order across two runs, a day's events
/// before its Log lines, a line older than 7 days, or days and times
/// in UTC and not the user's own would tell the story wrong.
#[test]
fn run_timeline_orders_last_7_local_days() {
    let mut test_tools = TestTools::new();
    let note = CardNote {
        log: vec![
            make_log_line("2026-12-06", "todo: by the user"),
            make_log_line("2026-12-07", "active: by worker-1"),
            make_log_line("2026-12-14", "note (hub): next: review PR #9"),
        ],
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert("DEMO-1".to_owned(), note);
    // The first two events are local `2026-12-06 23:59` and
    // `2026-12-07 00:30`, one on each side of the first day's start.
    write_run_events(
        &test_tools,
        "one",
        &[
            r#"{"at":"2026-12-06T21:59:00Z","event":"worker_added","name":"demo-1-impl","source":"launch"}"#,
            r#"{"at":"2026-12-06T22:30:00Z","event":"worker_added","name":"demo-1-impl","source":"adopt"}"#,
            r#"{"at":"2026-12-14T07:30:00Z","event":"delivered","name":"demo-1-impl","via":"prompt"}"#,
        ],
    );
    // Run `one`'s last event falls between these two, so reading the
    // runs in either order leaves the day's events out of time order.
    write_run_events(
        &test_tools,
        "two",
        &[
            r#"{"at":"2026-12-14T07:00:00Z","event":"report_recorded","name":"demo-1-impl","status":"completed"}"#,
            r#"{"at":"2026-12-14T08:00:00Z","event":"read","name":"demo-1-impl"}"#,
        ],
    );

    let lines = read_timeline(&test_tools, false);

    assert_eq!(
        lines,
        [
            "2026-12-07       active: by worker-1",
            "2026-12-07 00:30 worker_added name=demo-1-impl source=adopt",
            "2026-12-14       note (hub): next: review PR #9",
            "2026-12-14 09:00 report_recorded name=demo-1-impl status=completed",
            "2026-12-14 09:30 delivered name=demo-1-impl via=prompt",
            "2026-12-14 10:00 read name=demo-1-impl",
        ]
    );
}

/// A run that last wrote on the first of the last 7 days still holds
/// that day's events. Skipping it as too old, as a run of the day
/// before is skipped, would drop them with no error.
#[test]
fn run_timeline_reads_run_of_first_day() {
    let mut test_tools = TestTools::new();
    test_tools
        .cards
        .card_notes
        .insert("DEMO-1".to_owned(), CardNote::default());
    write_run_events(
        &test_tools,
        "one",
        &[r#"{"at":"2026-12-06T22:30:00Z","event":"read","name":"demo-1-impl"}"#],
    );
    // Local `2026-12-07 00:45`, which is in the first of the 7 days.
    set_run_changed(&test_tools, "one", "2026-12-06T22:45:00Z");

    let lines = read_timeline(&test_tools, false);

    assert_eq!(lines, ["2026-12-07 00:30 read name=demo-1-impl"]);
}

/// A run's event log holds every card's events. An event of `DEMO-12`
/// in the timeline of `DEMO-1` would blame the wrong card, and an
/// event that names the card only by `card`, by `names` or by a
/// session its Log links would be missing from its story.
#[test]
fn run_timeline_keeps_only_card_events() {
    let mut test_tools = TestTools::new();
    let note = CardNote {
        logged_sessions: vec![LoggedSession {
            name: "fix-uploads".to_owned(),
            session_id: "ses_1".to_owned(),
        }],
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert("DEMO-1".to_owned(), note);
    write_run_events(
        &test_tools,
        "one",
        &[
            r#"{"at":"2026-12-14T07:00:00Z","event":"merge_wait_told","card":"DEMO-1","why":"checks"}"#,
            r#"{"at":"2026-12-14T07:01:00Z","event":"listed","names":["docs-fix","demo-1-impl"],"state":"done"}"#,
            r#"{"at":"2026-12-14T07:02:00Z","event":"read","name":"fix-uploads"}"#,
            r#"{"at":"2026-12-14T07:03:00Z","event":"read","name":"demo-12-impl"}"#,
            r#"{"at":"2026-12-14T07:04:00Z","event":"merge_wait_told","card":"DEMO-12","why":"checks"}"#,
        ],
    );

    let lines = read_timeline(&test_tools, false);

    assert_eq!(
        lines,
        [
            "2026-12-14 09:00 merge_wait_told card=DEMO-1 why=checks",
            "2026-12-14 09:01 listed names=docs-fix,demo-1-impl state=done",
            "2026-12-14 09:02 read name=fix-uploads",
        ]
    );
}

/// The last line is cut off, as a write in progress leaves it, and the
/// one before it has no `event` word. Failing on either, or printing
/// it, would spoil the timeline of a card whose run is still going.
#[test]
fn run_timeline_skips_broken_lines() {
    let mut test_tools = TestTools::new();
    test_tools
        .cards
        .card_notes
        .insert("DEMO-1".to_owned(), CardNote::default());
    write_run_events(
        &test_tools,
        "one",
        &[
            r#"{"at":"2026-12-14T07:00:00Z","event":"read","name":"demo-1-impl"}"#,
            r#"{"at":"2026-12-14T07:01:00Z","name":"demo-1-impl"}"#,
            r#"{"at":"2026-12-14T07:02:00Z","event":"read","name":"demo-1-"#,
        ],
    );

    let lines = read_timeline(&test_tools, false);

    assert_eq!(lines, ["2026-12-14 09:00 read name=demo-1-impl"]);
}

/// Scripts read `--json`, where each line must parse by itself and an
/// event keeps the fields a plain line leaves out, such as `checks`.
#[test]
fn run_timeline_json_prints_each_entry() {
    let mut test_tools = TestTools::new();
    let note = CardNote {
        log: vec![make_log_line("2026-12-14", "active: by worker-1")],
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert("DEMO-1".to_owned(), note);
    let event = json!({
        "at": "2026-12-14T09:30:00Z",
        "event": "report_recorded",
        "name": "demo-1-impl",
        "checks": [{ "cmd": "make check", "exit": 0 }],
    });
    write_run_events(&test_tools, "one", &[&event.to_string()]);

    let lines = read_timeline(&test_tools, true);

    let printed: Vec<Value> = lines
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        printed,
        [
            json!({ "day": "2026-12-14", "log": "active: by worker-1" }),
            event
        ]
    );
}

/// The first line says where the card stands now, in the words the
/// board and `hub board --json` use, so the user reads the history
/// against it. Without it the user opens the board for each card.
#[test]
fn run_timeline_starts_with_card_state() {
    let mut test_tools = TestTools::new();
    let note = CardNote {
        log: vec![make_log_line("2026-12-14", "todo: by the user")],
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert("DEMO-1".to_owned(), note);
    test_tools
        .cards
        .stages
        .insert("DEMO-1".to_owned(), Stage::Todo);
    let has_criteria = ListedFacts {
        first_criterion: "The list shows ready cards".to_owned(),
        depends_on: Vec::new(),
    };
    test_tools
        .cards
        .listed_facts
        .insert("DEMO-1".to_owned(), has_criteria);

    let lines = read_timeline(&test_tools, false);
    let json_lines = read_timeline(&test_tools, true);

    assert_eq!(
        lines,
        [
            "state: ready, next: pick_up",
            "2026-12-14       todo: by the user",
        ]
    );
    let first: Value = serde_json::from_str(&json_lines[0]).unwrap();
    let state = &first["state"];
    assert_eq!(
        json!([state["key"], state["readiness"], state["next"]]),
        json!(["DEMO-1", "ready", "pick_up"])
    );
}

/// The board read needs Herdr, which is not running on every PC. A
/// failed board read costs only the state line, so the card's history
/// still prints wherever Herdr is down.
#[test]
fn run_timeline_prints_history_when_board_fails() {
    let mut test_tools = TestTools::new();
    let note = CardNote {
        log: vec![make_log_line("2026-12-14", "todo: by the user")],
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert("DEMO-1".to_owned(), note);
    test_tools.herdr.fail_next(
        "list_agents",
        HerdrError::Failed("herdr is not running".to_owned()),
    );

    let lines = read_timeline(&test_tools, false);

    assert_eq!(lines, ["2026-12-14       todo: by the user"]);
}

/// A failed `card list` must reach standard error, as a failed board
/// read does. Read as an empty list, it would drop an active card's
/// state line without a word, as if the card were done.
#[test]
fn timeline_names_failed_card_list_on_stderr() {
    let folder = TempFolder::new();
    // The fake `card` shows the card and fails every other command.
    let card = folder.path().join("card");
    let body = "#!/bin/sh\n\
                case \"$1\" in\n\
                show) printf '{\"key\": \"DEMO-1\"}' ;;\n\
                list) echo 'card: list is broken' >&2; exit 1 ;;\n\
                *) exit 1 ;;\n\
                esac\n";
    fs::write(&card, body).unwrap();
    fs::set_permissions(&card, fs::Permissions::from_mode(0o755)).unwrap();

    // The child gets only these variables, so the user's own cards and
    // Herdr are never reached.
    let output = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["timeline", "DEMO-1"])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env("HOME", folder.path())
        .env("HERDR_SOCKET_PATH", folder.path().join("herdr.sock"))
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let named = "hub: could not read the card's state: card: list is broken";
    assert!(stderr.contains(named), "{stderr}");
}

/// A mistyped key must exit 3 with a refusal, so a script can tell it
/// from a broken `card` command, which exits 1. The refusal names the
/// key, so the user sees which key was wrong.
#[test]
fn run_timeline_refuses_unknown_key() {
    let test_tools = TestTools::new();
    let key: CardKey = "DEMO-1".parse().unwrap();

    let result = run_timeline(&test_tools.tools(), &key, false, &make_now());

    let error = result.unwrap_err();
    assert!(matches!(error, HubError::NotDone(_)));
    assert_eq!(error.exit_code(), 3);
    assert_eq!(error.to_string(), "no card DEMO-1");
}

/// A `card` that fails, such as one with no vault, must exit 1 and not
/// read as a mistyped key, which exits 3.
#[test]
fn run_timeline_card_failure_exits_1() {
    let mut test_tools = TestTools::new();
    test_tools.cards.read_error = Some("card: no default vault".to_owned());
    let key: CardKey = "DEMO-1".parse().unwrap();

    let result = run_timeline(&test_tools.tools(), &key, false, &make_now());

    let error = result.unwrap_err();
    assert!(matches!(error, HubError::Card(_)));
    assert_eq!(error.exit_code(), 1);
}
