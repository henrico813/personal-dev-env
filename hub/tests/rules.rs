mod common;

use std::fs;
use std::path::Path;

use hub::commands::rules::AdapterStep::{self, Prepare, Run};
use hub::commands::rules::{run_approval_adapter, run_rules};
use hub::external::cards::Stage;
use jiff::civil::date;
use serde_json::{Value, json};

use common::TestTools;

/// A `rules.md` with one rule of each end kind. With
/// `make_rules_tools` on 2026-11-20, the first dated rule, the merge
/// order and the done card rule have ended.
const RULES: &str = "# Rules\n\
                     - untagged rule\n\
                     - lasting rule (until: never)\n\
                     - dated rule, ended (until: 2026-11-19)\n\
                     - dated rule, last day (until: 2026-11-20)\n\
                     - merge order (until: pr example/demo#39 merged)\n\
                     - open pull request rule (until: pr example/demo#40 merged)\n\
                     - done card rule (until: card DEMO-KB-007 done)\n\
                     - active card rule (until: card DEMO-KB-008 done)\n";

/// A run folder holding `RULES`, where pull request 39 merged, card
/// DEMO-KB-007 is done and DEMO-KB-008 is active.
fn make_rules_tools() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.pull_requests.merged = vec!["example/demo#39".to_owned()];
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Done);
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-008".to_owned(), Stage::Active);
    fs::write(test_tools.run_path().join("rules.md"), RULES).unwrap();
    test_tools
}

/// Runs `hub rules` on 2026-11-20, with `prune` when asked.
fn run_rules_on(test_tools: &TestTools, prune: bool) -> Vec<String> {
    run_rules(
        &test_tools.tools(),
        &test_tools.run(),
        date(2026, 11, 20),
        prune,
    )
    .unwrap()
    .lines
}

/// A new hub follows every line `hub rules` prints. An ended rule
/// printed makes it act on a stale decision, and a live rule hidden
/// makes it break one the user still wants.
#[test]
fn run_rules_prints_only_rules_not_ended() {
    let test_tools = make_rules_tools();

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            "# Rules",
            "- untagged rule",
            "- lasting rule (until: never)",
            "- dated rule, last day (until: 2026-11-20)",
            "- open pull request rule (until: pr example/demo#40 merged)",
            "- active card rule (until: card DEMO-KB-008 done)",
            "5 live rules, 3 ended",
        ]
    );
}

/// When a tag has a typo, the rule stays live with a warning, so a
/// broken check never hides a rule the user still wants.
#[test]
fn run_rules_warns_and_keeps_unchecked_rules() {
    let test_tools = TestTools::new();
    fs::write(
        test_tools.run_path().join("rules.md"),
        "- typo rule (until: tomorow)\n",
    )
    .unwrap();

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            "- typo rule (until: tomorow)",
            "1 live rules, 0 ended",
            "unchecked, unknown end 'tomorow': - typo rule (until: tomorow)",
        ]
    );
}

/// Prune rewrites `rules.md`. Each ended rule must reach the archive
/// and leave `rules.md`, and every other line, headings included, must
/// stay in order.
#[test]
fn run_rules_prune_archives_ended_rules() {
    let test_tools = make_rules_tools();

    let lines = run_rules_on(&test_tools, true);

    assert_eq!(
        lines,
        ["moved 3 ended rules to rules-archive.md; 5 live rules left"]
    );
    let rules = fs::read_to_string(test_tools.run_path().join("rules.md")).unwrap();
    assert_eq!(
        rules,
        "# Rules\n\
         - untagged rule\n\
         - lasting rule (until: never)\n\
         - dated rule, last day (until: 2026-11-20)\n\
         - open pull request rule (until: pr example/demo#40 merged)\n\
         - active card rule (until: card DEMO-KB-008 done)\n"
    );
    let archive = fs::read_to_string(test_tools.run_path().join("rules-archive.md")).unwrap();
    assert_eq!(
        archive,
        "- dated rule, ended (until: 2026-11-19)\n\
         - merge order (until: pr example/demo#39 merged)\n\
         - done card rule (until: card DEMO-KB-007 done)\n"
    );
}

/// A rule the tests approve.
const DAY_RULE: &str = "- keep app logs for a day";
/// The SHA-256 of `DAY_RULE` in lowercase hex, worked out outside hub.
const DAY_HASH: &str = "47795e91e042429c9985b01ea05a2232469a183be01c37a42ce6bb8e38255b76";
/// A second rule, for tests that need two.
const WEEK_RULE: &str = "- keep app logs for a week";

/// Sends one call to `hub approval` for the run folder at `folder`,
/// on 2026-12-01. `request`, the program that asks the user before
/// an agent changes `rules.md`, calls it twice. Prepare checks the proposed
/// lines and returns the approval card, a summary of the change that the
/// user reads. Run writes the lines after the user's yes. `body` is the
/// prepare input or the run payload.
fn call_adapter(folder: &Path, step: AdapterStep, action: &str, body: Value) -> Value {
    let mut call = json!({
        "protocol": 1,
        "tool": "hub-rules",
        "action": action,
        "directory": folder,
        "request_id": "req-1",
    });
    let key = match step {
        Prepare => "input",
        Run => "payload",
    };
    call[key] = body;
    let outcome = run_approval_adapter(step, &call.to_string(), date(2026, 12, 1)).unwrap();
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// Takes a proposal through both steps, as `request` does when the
/// user says yes. It sends the proposal to prepare, sends the payload prepare
/// returned to run, and returns run's reply.
fn approve_proposal(folder: &Path, action: &str, proposal: Value) -> Value {
    let prepared = call_adapter(folder, Prepare, action, proposal);
    assert_eq!(prepared.get("refused"), None, "prepare refused {action}");
    call_adapter(folder, Run, action, prepared["payload"].clone())
}

/// Reads `rules-approved.json` in the run folder at `folder`.
fn read_approved(folder: &Path) -> Value {
    let text = fs::read_to_string(folder.join("rules-approved.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Prepare refuses proposed lines that run could not write exactly as the
/// card shows them. Without the refusal, the user's yes could fail in run.
/// Run could also write two rules where the card marked one, write a line
/// `hub rules` does not count as a rule, or record a hash for an add line
/// that an adopt never writes.
#[test]
fn prepare_refuses_unwritable_proposals() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    let cases = [
        (
            "old line is gone",
            "change-rules",
            json!({"remove": [WEEK_RULE], "add": ["- keep app logs for an hour"]}),
            format!("'{WEEK_RULE}' is not in rules.md"),
        ),
        (
            "new line is already there",
            "add-rules",
            json!({"add": [DAY_RULE]}),
            format!("'{DAY_RULE}' is already in rules.md"),
        ),
        (
            "one line holds two",
            "add-rules",
            json!({"add": ["- keep logs\n- delete logs"]}),
            r#""- keep logs\n- delete logs" holds a line break"#.to_owned(),
        ),
        (
            "new line is not a rule",
            "add-rules",
            json!({"add": ["keep app logs"]}),
            "'keep app logs' does not start with '- ', so it is not a rule".to_owned(),
        ),
        (
            "lines of the wrong kind for the action",
            "adopt-rules",
            json!({"add": [WEEK_RULE]}),
            "adopt-rules takes adopt lines only".to_owned(),
        ),
    ];

    for (case_name, action, proposal, refusal) in cases {
        let reply = call_adapter(&folder, Prepare, action, proposal);

        assert_eq!(
            reply,
            json!({"protocol": 1, "refused": refusal}),
            "{case_name}"
        );
    }
}

/// A one-line proposal has its line as the card's subject and `phone` set
/// to `ask`, so the phone question shows the whole line. A longer one sets
/// `notice`, so the user answers on a screen that shows every line.
#[test]
fn prepare_puts_only_one_line_on_phone() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();

    let one = call_adapter(&folder, Prepare, "add-rules", json!({"add": [DAY_RULE]}));
    let both = json!({"add": [DAY_RULE, WEEK_RULE]});
    let two = call_adapter(&folder, Prepare, "add-rules", both);

    assert_eq!(
        (&one["card"]["subject"], &one["card"]["phone"]),
        (&json!(DAY_RULE), &json!("ask"))
    );
    assert_eq!(two["card"]["phone"], "notice");
}

/// The card's diff is the only place the user reads a change of two or more
/// lines before the yes. A removed line without `-`, or an added line
/// without `+`, would show a different change. The payload, which is all
/// that run writes, must hold the same lines as the diff.
#[test]
fn prepare_card_shows_change_as_diff() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("{WEEK_RULE}\n")).unwrap();

    let change = json!({"remove": [WEEK_RULE], "add": [DAY_RULE]});
    let reply = call_adapter(&folder, Prepare, "change-rules", change);

    let diff = format!("-{WEEK_RULE}\n+{DAY_RULE}");
    assert_eq!(reply["card"]["preview"]["text"], json!(diff));
    let full = format!("rules.md in {}\n{diff}", folder.display());
    assert_eq!(reply["card"]["full"], json!(full));
    assert_eq!(
        reply["payload"],
        json!({"add": [DAY_RULE], "remove": [WEEK_RULE], "adopt": []})
    );
}

/// An agent files a change for the folder it runs `request` in, which can
/// be another hub's run folder. The card is all the user reads, so without
/// the folder on it a yes could change the rules of a hub the user did not
/// mean.
#[test]
fn prepare_card_names_the_run_folder() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();

    let reply = call_adapter(&folder, Prepare, "add-rules", json!({"add": [DAY_RULE]}));

    let folder_name = folder.file_name().unwrap().to_str().unwrap();
    assert_eq!(
        reply["card"]["where"],
        json!(format!("{folder_name}/rules.md"))
    );
    let full = format!("rules.md in {}\n+{DAY_RULE}", folder.display());
    assert_eq!(reply["card"]["full"], json!(full));
}

/// Sends a prepare call whose `input` is `file_text` byte for byte, as
/// `request` sends an agent's file. `call_adapter` cannot send a key
/// twice, since its body is a parsed value.
fn send_file_to_prepare(folder: &Path, action: &str, file_text: &str) -> Value {
    let call = format!(
        r#"{{"protocol": 1, "tool": "hub-rules", "action": "{action}", "directory": {}, "request_id": "req-1", "input": {file_text}}}"#,
        json!(folder)
    );
    let outcome = run_approval_adapter(Prepare, &call, date(2026, 12, 1)).unwrap();
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// An agent writes the request file, so it can hold more than the lines to
/// write, such as a diff of other lines, a path to another file or one key
/// twice. Prepare must refuse each such file. If it dropped the extra part
/// and went on, the agent would believe the user approved something the
/// card never showed.
#[test]
fn prepare_refuses_files_with_unshown_parts() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let cases = [
        (
            "a diff beside the lines",
            "add-rules",
            r#"{"add": ["- keep logs"], "diff": "+- delete logs"}"#,
            "unknown field `diff`, expected one of `add`, `remove`, `adopt`",
        ),
        (
            "a path to another file",
            "add-rules",
            r#"{"add": ["- keep logs"], "path": "other/rules.md"}"#,
            "unknown field `path`, expected one of `add`, `remove`, `adopt`",
        ),
        (
            "one key twice",
            "add-rules",
            r#"{"add": ["- keep logs"], "add": ["- delete logs"]}"#,
            "duplicate field `add`",
        ),
        (
            "text where a list belongs",
            "add-rules",
            r#"{"add": "- keep logs"}"#,
            r#"invalid type: string "- keep logs", expected a sequence"#,
        ),
        (
            "a list in place of the object",
            "add-rules",
            r#"[["- keep logs"]]"#,
            "the request file does not hold one JSON object",
        ),
        (
            "one line twice",
            "add-rules",
            r#"{"add": ["- keep logs", "- keep logs"]}"#,
            "'- keep logs' is listed twice",
        ),
        (
            "an action hub does not know",
            "delete-rules",
            r#"{"remove": ["- keep logs"]}"#,
            "unknown action delete-rules",
        ),
    ];

    for (case_name, action, file_text, refusal) in cases {
        let reply = send_file_to_prepare(&folder, action, file_text);

        assert_eq!(
            reply,
            json!({"protocol": 1, "refused": refusal}),
            "{case_name}"
        );
    }
}

/// Run writes the payload that prepare returned, after the user's yes. A
/// line it altered would be a rule the user never read. Run also records the
/// line's hash with the request's ID and the day.
#[test]
fn add_rules_writes_line_and_hash() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("# Rules\n{WEEK_RULE}\n")).unwrap();

    let reply = approve_proposal(&folder, "add-rules", json!({"add": [DAY_RULE]}));

    assert_eq!(reply["exit"], 0);
    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("# Rules\n{WEEK_RULE}\n{DAY_RULE}\n"));
    assert_eq!(
        read_approved(&folder),
        json!({"version": 1, "lines": {DAY_HASH: {"request": "req-1", "approved": "2026-12-01"}}})
    );
}

/// When `rules.md` changed after the user saw the card, run writes nothing,
/// since the card no longer shows what a write would do. Its reply sets
/// `unchanged` to true, which lets `request` ask again.
#[test]
fn adapter_run_fails_on_changed_rules_file() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    // The remove line is only the start of the line in `rules.md`, so a
    // match on part of a line would let it through. The add line is already
    // in the file, and the adopt line is not in it.
    let payloads = [
        ("end-rules", json!({"remove": ["- keep app logs"]})),
        ("add-rules", json!({"add": [DAY_RULE]})),
        ("adopt-rules", json!({"adopt": [WEEK_RULE]})),
    ];

    for (action, payload) in payloads {
        let reply = call_adapter(&folder, Run, action, payload);

        assert_eq!(
            reply,
            json!({
                "protocol": 1,
                "exit": 1,
                "output": "rules.md changed since the request; ask again",
                "unchanged": true,
            }),
            "{action}"
        );
        let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
        assert_eq!(rules, format!("{DAY_RULE}\n"), "{action}");
        assert!(!folder.join("rules-approved.json").exists(), "{action}");
        assert!(!folder.join("rules-archive.md").exists(), "{action}");
    }
}

/// Run gets its payload from the saved request, not from prepare itself.
/// A payload that prepare would refuse must fail before any write. Otherwise
/// run could record a hash for a line it never wrote, or write a line that
/// is no rule, and no card could have shown the user that change.
#[test]
fn adapter_run_refuses_payloads_prepare_refuses() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    let payloads = [
        (
            "adopt-rules",
            json!({"add": [WEEK_RULE]}),
            "adopt-rules takes adopt lines only",
        ),
        (
            "add-rules",
            json!({"add": ["keep app logs"]}),
            "'keep app logs' does not start with '- ', so it is not a rule",
        ),
        (
            "add-rules",
            json!({"add": [WEEK_RULE, WEEK_RULE]}),
            "'- keep app logs for a week' is listed twice",
        ),
    ];

    for (action, payload, reason) in payloads {
        let reply = call_adapter(&folder, Run, action, payload);

        assert_eq!(
            reply,
            json!({"protocol": 1, "exit": 1, "output": reason, "unchanged": true}),
            "{reason}"
        );
        let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
        assert_eq!(rules, format!("{DAY_RULE}\n"), "{reason}");
        assert!(!folder.join("rules-approved.json").exists(), "{reason}");
    }
}

/// The `end-rules` action moves the line to `rules-archive.md`, so the user
/// can still read a rule that ended. It also drops the line's hash, so the
/// same line written back by hand has no hash.
#[test]
fn end_rules_archives_line_drops_hash() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    // The ended line is the start of the kept one, so a match on part of a
    // line would remove both.
    let ended = "- keep app logs";
    let both = json!({"add": [ended, DAY_RULE]});
    approve_proposal(&folder, "add-rules", both);

    approve_proposal(&folder, "end-rules", json!({"remove": [ended]}));

    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("{DAY_RULE}\n"));
    let archive = fs::read_to_string(folder.join("rules-archive.md")).unwrap();
    assert_eq!(archive, format!("{ended}\n"));
    let approved = read_approved(&folder);
    let hashes: Vec<&String> = approved["lines"].as_object().unwrap().keys().collect();
    assert_eq!(hashes, [DAY_HASH]);
}

/// Adopt records rules already in `rules.md`, such as ones written before
/// approvals existed. It must record each line's hash and leave `rules.md`
/// byte for byte as it was. A rewrite would change a file the user only
/// asked to record lines from.
#[test]
fn adopt_rules_records_hash_keeps_file() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let rules = format!("# Rules\n{DAY_RULE}");
    fs::write(folder.join("rules.md"), &rules).unwrap();

    approve_proposal(&folder, "adopt-rules", json!({"adopt": [DAY_RULE]}));

    assert_eq!(fs::read_to_string(folder.join("rules.md")).unwrap(), rules);
    let approved = read_approved(&folder);
    let hashes: Vec<&String> = approved["lines"].as_object().unwrap().keys().collect();
    assert_eq!(hashes, [DAY_HASH]);
}

/// Prune drops the hash of each rule it archives, so a hand-written copy
/// of an ended rule has no hash.
#[test]
fn run_rules_prune_drops_approved_hashes() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let ended = "- keep app logs (until: 2026-11-19)";
    approve_proposal(&folder, "add-rules", json!({"add": [ended, DAY_RULE]}));

    run_rules_on(&test_tools, true);

    let approved = read_approved(&folder);
    let hashes: Vec<&String> = approved["lines"].as_object().unwrap().keys().collect();
    assert_eq!(hashes, [DAY_HASH]);
}

/// A damaged `rules-approved.json` stops run and prune before either writes
/// a file. If hub read the damaged file as empty, its next write would erase
/// every earlier approval.
#[test]
fn damaged_approved_file_stops_every_write() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    let rules = format!("{WEEK_RULE}\n- keep app logs (until: 2026-11-19)\n");
    fs::write(folder.join("rules.md"), &rules).unwrap();
    fs::write(folder.join("rules-approved.json"), "{").unwrap();
    let today = date(2026, 11, 20);

    let reply = call_adapter(&folder, Run, "add-rules", json!({"add": [DAY_RULE]}));
    let pruned = run_rules(&test_tools.tools(), &test_tools.run(), today, true);

    assert_eq!(reply["exit"], 1);
    assert_eq!(reply["unchanged"], true);
    assert!(pruned.is_err());
    assert_eq!(read("rules.md"), rules);
    assert_eq!(read("rules-approved.json"), "{");
    assert!(!folder.join("rules-archive.md").exists());
}
