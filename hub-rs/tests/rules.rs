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

/// Prune is the one command that writes rules. Each ended rule must
/// reach the archive and leave `rules.md`, and every other line,
/// headings included, must stay in order.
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
/// A rule that `DAY_RULE` replaces in a change.
const WEEK_RULE: &str = "- keep app logs for a week";

/// Sends one adapter call for the run folder at `folder`, as pdev does,
/// on 2026-12-01. `body` is the prepare input or the run payload.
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

/// Reads `rules-approved.json` in the run folder at `folder`.
fn read_approved(folder: &Path) -> Value {
    let text = fs::read_to_string(folder.join("rules-approved.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// A change to a line that is gone could never run, so prepare refuses
/// it before the user is asked.
#[test]
fn prepare_refuses_missing_old_line() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();

    let change = json!({"remove": [WEEK_RULE], "add": ["- keep app logs for an hour"]});
    let reply = call_adapter(&folder, Prepare, "change-rules", change);

    assert_eq!(
        reply,
        json!({"protocol": 1, "refused": format!("'{WEEK_RULE}' is not in rules.md")})
    );
}

/// Only a one-line proposal asks on the phone, where the line fits as
/// the subject. A longer one gets a count and waits for a screen.
#[test]
fn prepare_card_subject_and_phone_by_lines() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();

    let one = call_adapter(&folder, Prepare, "add-rules", json!({"add": [DAY_RULE]}));
    let both = json!({"add": [DAY_RULE, WEEK_RULE]});
    let two = call_adapter(&folder, Prepare, "add-rules", both);

    assert_eq!(
        (&one["card"]["subject"], &one["card"]["phone"]),
        (&json!(DAY_RULE), &json!("ask"))
    );
    assert_eq!(
        (&two["card"]["subject"], &two["card"]["phone"]),
        (&json!("2 new lines"), &json!("notice"))
    );
}

/// The user says yes to this diff, so each line must carry its own mark.
#[test]
fn prepare_card_shows_change_as_diff() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("{WEEK_RULE}\n")).unwrap();

    let change = json!({"remove": [WEEK_RULE], "add": [DAY_RULE]});
    let reply = call_adapter(&folder, Prepare, "change-rules", change);

    let diff = json!(format!("-{WEEK_RULE}\n+{DAY_RULE}"));
    assert_eq!(reply["card"]["full"], diff);
    assert_eq!(reply["card"]["preview"]["text"], diff);
}

/// A run after the user's yes is the one write of new rules. The line
/// must land in `rules.md` exactly, and its hash must record the request.
#[test]
fn run_writes_lines_and_hashes() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("# Rules\n{WEEK_RULE}\n")).unwrap();

    let reply = call_adapter(&folder, Run, "add-rules", json!({"add": [DAY_RULE]}));

    assert_eq!(
        reply,
        json!({
            "protocol": 1,
            "exit": 0,
            "output": "approved; added 1, removed 0 and adopted 0 lines in rules.md",
            "unchanged": false,
        })
    );
    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("# Rules\n{WEEK_RULE}\n{DAY_RULE}\n"));
    assert_eq!(
        read_approved(&folder),
        json!({"version": 1, "lines": {DAY_HASH: {"request": "req-1", "approved": "2026-12-01"}}})
    );
}

/// When `rules.md` changed after the user saw the card, the run writes
/// nothing and replies `unchanged`. pdev then reports a failed run, not
/// a half-done one.
#[test]
fn run_refuses_changed_file() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    // A remove line that is gone, then an add line already present.
    let payloads = [
        ("end-rules", json!({"remove": [WEEK_RULE]})),
        ("add-rules", json!({"add": [DAY_RULE]})),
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
    }
}

/// A changed rule loses its approval in the same run, so a copy of it
/// written back by hand is not approved.
#[test]
fn change_run_replaces_line_and_its_hash() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    call_adapter(&folder, Run, "add-rules", json!({"add": [WEEK_RULE]}));

    let change = json!({"remove": [WEEK_RULE], "add": [DAY_RULE]});
    call_adapter(&folder, Run, "change-rules", change);

    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("{DAY_RULE}\n"));
    let approved = read_approved(&folder);
    let hashes: Vec<&String> = approved["lines"].as_object().unwrap().keys().collect();
    assert_eq!(hashes, [DAY_HASH]);
}

/// An ended rule must reach the archive and lose its approval, or it
/// leaves `rules.md` with no record and a copy written back stays approved.
#[test]
fn end_run_archives_line_and_drops_hash() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let both = json!({"add": [WEEK_RULE, DAY_RULE]});
    call_adapter(&folder, Run, "add-rules", both);

    call_adapter(&folder, Run, "end-rules", json!({"remove": [WEEK_RULE]}));

    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("{DAY_RULE}\n"));
    let archive = fs::read_to_string(folder.join("rules-archive.md")).unwrap();
    assert_eq!(archive, format!("{WEEK_RULE}\n"));
    let approved = read_approved(&folder);
    let hashes: Vec<&String> = approved["lines"].as_object().unwrap().keys().collect();
    assert_eq!(hashes, [DAY_HASH]);
}

/// Adopt records rules written before approvals existed. It must record
/// each line's hash and leave `rules.md` byte for byte as it was.
#[test]
fn adopt_run_records_hash_keeps_rules_file() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let rules = format!("# Rules\n{DAY_RULE}");
    fs::write(folder.join("rules.md"), &rules).unwrap();

    call_adapter(&folder, Run, "adopt-rules", json!({"adopt": [DAY_RULE]}));

    assert_eq!(fs::read_to_string(folder.join("rules.md")).unwrap(), rules);
    assert_eq!(
        read_approved(&folder),
        json!({"version": 1, "lines": {DAY_HASH: {"request": "req-1", "approved": "2026-12-01"}}})
    );
}

/// Prune drops the hash of each rule it archives, so a hand-written copy
/// of an ended rule is not approved again.
#[test]
fn prune_drops_hashes() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let ended = "- keep app logs (until: 2026-11-19)";
    call_adapter(&folder, Run, "add-rules", json!({"add": [ended, DAY_RULE]}));

    run_rules_on(&test_tools, true);

    let approved = read_approved(&folder);
    let hashes: Vec<&String> = approved["lines"].as_object().unwrap().keys().collect();
    assert_eq!(hashes, [DAY_HASH]);
}

/// Read as empty, a damaged hash file would be rewritten without the earlier approvals.
#[test]
fn damaged_approved_file_stops_run_and_prune() {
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
