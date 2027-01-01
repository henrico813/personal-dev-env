//! Tests of `hub queue`.

use std::fs;

use hub::external::cards::Stage;
use hub::sessions::pickup::{
    QueuePlace, run_queue_add, run_queue_list, run_queue_move, run_queue_pause, run_queue_remove,
    run_queue_start,
};
use hub::shared::HubError;
use serde_json::json;

use crate::common::{ListedFacts, TestTools, make_time, read_wait_log};
use crate::sessions::{add_card, make_start_tools};

/// The time every `hub queue` call here runs at.
const NOW: &str = "2026-11-11T22:14:00+00:00[UTC]";

/// A key whose worker name, `demoverylongprojectname-kb-001-impl`, has 35
/// characters, more than Herdr's 32.
const LONG_KEY: &str = "DEMOVERYLONGPROJECTNAME-KB-001";

/// The tools of `make_start_tools`, where DEMO-1, DEMO-4 and DEMO-5 are
/// ready todo cards whose criteria hash is `h1`.
fn make_queue_tools() -> TestTools {
    let mut test_tools = make_start_tools();
    for key in ["DEMO-4", "DEMO-5"] {
        let ready = ListedFacts {
            first_criterion: "A failed upload retries.".to_owned(),
            depends_on: Vec::new(),
        };
        add_card(&mut test_tools, key, Stage::Todo, ready);
    }
    for key in ["DEMO-1", "DEMO-4", "DEMO-5"] {
        let hashes = &mut test_tools.cards.criteria_hashes;
        hashes.insert(key.to_owned(), "h1".to_owned());
    }
    test_tools
}

/// Runs `hub queue add KEY` at NOW and returns its line. Its clock
/// reads NOW too, so the card counts as approved when later calls here
/// begin their `card list`.
fn add_to_queue(test_tools: &TestTools, key: &str) -> Result<String, HubError> {
    let now = make_time(NOW);
    let read_clock = || make_time(NOW).timestamp();
    let outcome = run_queue_add(&test_tools.tools(), &key.parse().unwrap(), &now, read_clock)?;
    Ok(outcome.lines.join("\n"))
}

/// Returns the lines `hub queue list` prints.
fn list_queue(test_tools: &TestTools) -> Vec<String> {
    let now = make_time(NOW);
    run_queue_list(&test_tools.tools(), &now).unwrap().lines
}

/// Writes TEXT as the queue file, as an older hub or a hand edit left it.
fn write_queue_file(test_tools: &TestTools, text: &str) {
    let hub_folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&hub_folder).unwrap();
    fs::write(hub_folder.join("pickup-queue.json"), text).unwrap();
}

/// A queued card can start with no one at the screen, so `add` must
/// refuse every card `hub start` refuses, with the same line, and
/// queue nothing.
#[test]
fn run_queue_add_refuses_unready_card() {
    let mut test_tools = make_queue_tools();
    let ready = ListedFacts {
        first_criterion: "A failed upload retries.".to_owned(),
        depends_on: Vec::new(),
    };
    add_card(&mut test_tools, LONG_KEY, Stage::Todo, ready);
    let hashes = &mut test_tools.cards.criteria_hashes;
    hashes.insert(LONG_KEY.to_owned(), "h1".to_owned());
    let cases = [
        (
            "not-todo",
            "DEMO-2",
            "DEMO-2 not todo (active): only a todo card starts",
        ),
        (
            "name-too-long",
            LONG_KEY,
            "demoverylongprojectname-kb-001-impl is not an agent name",
        ),
    ];

    for (case_name, key, refusal) in cases {
        let error = add_to_queue(&test_tools, key).unwrap_err();

        assert_eq!(error.to_string(), refusal, "{case_name}");
        assert_eq!(error.exit_code(), 3, "{case_name}");
        let lines = list_queue(&test_tools);
        let empty = ["queue paused, 0 of 10 started today"];
        assert_eq!(lines, empty, "{case_name}");
    }
}

/// A second add of a queued card whose criteria did not change must
/// say where the card is and keep its place, so it moves nothing.
#[test]
fn run_queue_add_reports_card_already_queued() {
    let test_tools = make_queue_tools();
    add_to_queue(&test_tools, "DEMO-1").unwrap();
    add_to_queue(&test_tools, "DEMO-4").unwrap();

    let again = add_to_queue(&test_tools, "DEMO-1").unwrap();

    assert_eq!(again, "DEMO-1 already queued as q1");
    let items = &list_queue(&test_tools)[1..];
    assert_eq!(items, ["q1 DEMO-1 ready", "q2 DEMO-4 ready"]);
}

/// The queue starts only the text the user approved. A card whose
/// criteria changed after `add` must show as `reapprove` until the
/// user adds it again, which keeps its place.
#[test]
fn run_queue_add_again_approves_changed_criteria() {
    let mut test_tools = make_queue_tools();
    add_to_queue(&test_tools, "DEMO-1").unwrap();
    add_to_queue(&test_tools, "DEMO-4").unwrap();
    let queued = list_queue(&test_tools);
    let hashes = &mut test_tools.cards.criteria_hashes;
    hashes.insert("DEMO-1".to_owned(), "h2".to_owned());
    let changed = list_queue(&test_tools);

    let again = add_to_queue(&test_tools, "DEMO-1").unwrap();

    assert_eq!(queued[1], "q1 DEMO-1 ready");
    assert_eq!(changed[1], "q1 DEMO-1 reapprove");
    assert_eq!(again, "queued DEMO-1 as q1");
    let items = &list_queue(&test_tools)[1..];
    assert_eq!(items, ["q1 DEMO-1 ready", "q2 DEMO-4 ready"]);
}

/// The order is the order cards start in, so each move must land the
/// card on the place it names and keep the others in order.
#[test]
fn run_queue_move_puts_card_at_place() {
    let test_tools = make_queue_tools();
    for key in ["DEMO-1", "DEMO-4", "DEMO-5"] {
        add_to_queue(&test_tools, key).unwrap();
    }
    let tools = test_tools.tools();
    let now = make_time(NOW);

    let to_first = run_queue_move(&tools, &"DEMO-5".parse().unwrap(), QueuePlace::To(1), &now);
    let up = run_queue_move(&tools, &"DEMO-4".parse().unwrap(), QueuePlace::Up, &now);
    let down = run_queue_move(&tools, &"DEMO-5".parse().unwrap(), QueuePlace::Down, &now);

    assert_eq!(to_first.unwrap().lines, ["moved DEMO-5 to q1"]);
    assert_eq!(up.unwrap().lines, ["moved DEMO-4 to q2"]);
    assert_eq!(down.unwrap().lines, ["moved DEMO-5 to q2"]);
    let items = &list_queue(&test_tools)[1..];
    assert_eq!(
        items,
        ["q1 DEMO-4 ready", "q2 DEMO-5 ready", "q3 DEMO-1 ready"]
    );
}

/// The user may type a place past the end, such as `--to 9` with three
/// cards. The move must put the card last and not stop the command.
#[test]
fn run_queue_move_clamps_place_past_end() {
    let test_tools = make_queue_tools();
    for key in ["DEMO-1", "DEMO-4", "DEMO-5"] {
        add_to_queue(&test_tools, key).unwrap();
    }

    let now = make_time(NOW);

    let moved = run_queue_move(
        &test_tools.tools(),
        &"DEMO-1".parse().unwrap(),
        QueuePlace::To(9),
        &now,
    );

    assert_eq!(moved.unwrap().lines, ["moved DEMO-1 to q3"]);
    let items = &list_queue(&test_tools)[1..];
    assert_eq!(
        items,
        ["q1 DEMO-4 ready", "q2 DEMO-5 ready", "q3 DEMO-1 ready"]
    );
}

/// Removing a card must take only that card off the queue and keep
/// the others in the order the user gave.
#[test]
fn run_queue_remove_keeps_others_in_order() {
    let test_tools = make_queue_tools();
    for key in ["DEMO-1", "DEMO-4", "DEMO-5"] {
        add_to_queue(&test_tools, key).unwrap();
    }

    let now = make_time(NOW);

    let removed = run_queue_remove(&test_tools.tools(), &"DEMO-1".parse().unwrap(), &now);

    assert_eq!(removed.unwrap().lines, ["removed DEMO-1"]);
    let items = &list_queue(&test_tools)[1..];
    assert_eq!(items, ["q1 DEMO-4 ready", "q2 DEMO-5 ready"]);
}

/// Pause is the user's off switch for automatic starts, and it matters
/// most when the vault is down. It must turn the queue off with `card`
/// failing and keep every queued card.
#[test]
fn run_queue_pause_works_when_card_fails() {
    let mut test_tools = make_queue_tools();
    add_to_queue(&test_tools, "DEMO-1").unwrap();
    add_to_queue(&test_tools, "DEMO-4").unwrap();
    run_queue_start(&test_tools.tools(), &make_time(NOW)).unwrap();
    test_tools.cards.read_error = Some("vault not mounted".to_owned());

    let outcome = run_queue_pause(&test_tools.tools()).unwrap();

    assert_eq!(outcome.lines, ["queue paused"]);
    test_tools.cards.read_error = None;
    assert_eq!(
        list_queue(&test_tools),
        [
            "queue paused, 0 of 10 started today",
            "q1 DEMO-1 ready",
            "q2 DEMO-4 ready"
        ]
    );
}

/// A card that left todo can no longer start. Listing it would give it
/// a place that `/qt` and the board do not show.
#[test]
fn run_queue_list_hides_card_left_todo() {
    let mut test_tools = make_queue_tools();
    add_to_queue(&test_tools, "DEMO-1").unwrap();
    add_to_queue(&test_tools, "DEMO-4").unwrap();

    test_tools
        .cards
        .stages
        .insert("DEMO-1".to_owned(), Stage::Active);

    let items = &list_queue(&test_tools)[1..];
    assert_eq!(items, ["q1 DEMO-4 ready"]);
}

/// A card that left todo can no longer start, so an edit must take it
/// out of the file. Kept, it would hold a place in the file that
/// `hub queue list` hides.
#[test]
fn run_queue_add_drops_card_left_todo() {
    let test_tools = make_queue_tools();
    let queued_before = json!({
        "state": "paused",
        "items": [
            {"key": "DEMO-2", "criteria_sha256": "h1", "approved_at": "2026-11-11T21:00:00Z"}
        ],
        "launches": [],
        "starts_today": 0,
        "day": null
    });
    write_queue_file(&test_tools, &queued_before.to_string());

    let line = add_to_queue(&test_tools, "DEMO-4").unwrap();

    assert_eq!(line, "queued DEMO-4 as q1");
    let path = test_tools.state_folder().join("hub/pickup-queue.json");
    let text = fs::read_to_string(path).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(saved["items"].as_array().unwrap().len(), 1);
    assert_eq!(saved["items"][0]["key"], "DEMO-4");
}

/// A slow or half-mounted `card list` can leave a queued card out. An
/// edit that dropped it would lose the user's order with no message.
#[test]
fn run_queue_add_keeps_unlisted_card() {
    let mut test_tools = make_queue_tools();
    add_to_queue(&test_tools, "DEMO-1").unwrap();
    add_to_queue(&test_tools, "DEMO-4").unwrap();
    test_tools.cards.stages.remove("DEMO-4");

    add_to_queue(&test_tools, "DEMO-5").unwrap();

    let items = &list_queue(&test_tools)[1..];
    assert_eq!(
        items,
        ["q1 DEMO-1 ready", "q2 DEMO-4 not listed", "q3 DEMO-5 ready"]
    );
}

/// Failed starts pause the queue. If `start` kept them, the next pass
/// would see them and pause it again at once. An `ok` launch is the
/// only record of an automatic start, so it must stay.
#[test]
fn run_queue_start_drops_only_failed_launches() {
    let test_tools = make_queue_tools();
    let paused = json!({
        "state": "paused",
        "items": [],
        "launches": [
            {"key": "DEMO-6", "session": "demo-6-impl", "started_at": "2026-11-11T20:00:00Z", "result": "ok"},
            {"key": "DEMO-7", "session": null, "started_at": "2026-11-11T21:00:00Z", "result": "failed"},
            {"key": "DEMO-8", "session": null, "started_at": "2026-11-11T21:30:00Z", "result": "failed"}
        ],
        "starts_today": 3,
        "day": "2026-11-11"
    });
    write_queue_file(&test_tools, &paused.to_string());

    let now = make_time(NOW);
    let outcome = run_queue_start(&test_tools.tools(), &now).unwrap();

    assert_eq!(outcome.lines, ["queue on"]);
    assert_eq!(
        list_queue(&test_tools),
        [
            "queue on, 3 of 10 started today",
            "DEMO-6 ok demo-6-impl 2h14m"
        ]
    );
}

/// A queue file that cannot be parsed still holds the user's order.
/// An edit that read it as empty would replace it and lose every card.
#[test]
fn run_queue_add_keeps_broken_queue_file() {
    let test_tools = make_queue_tools();
    write_queue_file(&test_tools, "{\"state\": ");

    let error = add_to_queue(&test_tools, "DEMO-1").unwrap_err();

    assert_eq!(error.exit_code(), 1);
    let path = test_tools.state_folder().join("hub/pickup-queue.json");
    assert_eq!(fs::read_to_string(path).unwrap(), "{\"state\": ");
}

/// Only skill text keeps agents off `add` and `start`, so a review
/// needs a log line for each use, with the command and its caller.
#[test]
fn run_queue_add_and_start_log_caller() {
    let test_tools = make_queue_tools();
    let now = make_time(NOW);

    add_to_queue(&test_tools, "DEMO-1").unwrap();
    run_queue_start(&test_tools.tools(), &now).unwrap();

    let log = read_wait_log(test_tools.state_folder());
    assert_eq!(log.len(), 2);
    assert_eq!(log[0]["event"], "user_command");
    assert_eq!(log[0]["text"], "hub queue add DEMO-1");
    assert_eq!(log[0]["by"], "demo-hub");
    assert_eq!(log[1]["text"], "hub queue start");
    assert_eq!(log[1]["by"], "demo-hub");
}
