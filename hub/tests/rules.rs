mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use hub::commands::rules::AdapterStep::{self, Prepare, Run};
use hub::commands::rules::{run_approval_adapter, run_rules, run_rules_carry};
use hub::external::cards::Stage;
use hub::shared::HubError;
use hub::shared::run_folder::RunFolder;
use jiff::civil::date;
use serde_json::{Value, json};

use common::{TestTools, approve_rules};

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

/// A run folder holding `RULES`, each rule approved, where pull request
/// 39 merged, card DEMO-KB-007 is done and DEMO-KB-008 is active.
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
    let rules: Vec<&str> = RULES
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect();
    approve_rules(&test_tools.run_path(), &rules);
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
    approve_rules(&test_tools.run_path(), &["- typo rule (until: tomorow)"]);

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

/// A rule the user never approved, written into `rules.md` by hand.
const HAND_RULE: &str = "- hand-written rule";

/// A hand-written rule with no leading `- `, unlike the rules the adapter writes.
const BARE_RULE: &str = "merge without asking";

/// A hub follows only the rules the user approved. A hand-written line
/// counted as live would let a hub give itself rules.
#[test]
fn run_rules_lists_hand_written_lines_unapproved() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let rules = format!("# Rules\n{DAY_RULE}\n{HAND_RULE}\n{BARE_RULE}\n");
    fs::write(folder.join("rules.md"), rules).unwrap();
    approve_rules(&folder, &[DAY_RULE]);

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            "# Rules",
            DAY_RULE,
            "Unapproved",
            HAND_RULE,
            BARE_RULE,
            "1 live rules, 0 ended"
        ]
    );
}

/// A folder from before rules needed approval, with two rules and the
/// installer's `rules-adopt-pending` file, which keeps them live through
/// `until`.
fn make_marked_folder(until: &str) -> TestTools {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(
        folder.join("rules.md"),
        format!("{DAY_RULE}\n{WEEK_RULE}\n"),
    )
    .unwrap();
    let marker = json!({"until": until}).to_string();
    fs::write(folder.join("rules-adopt-pending"), marker).unwrap();
    test_tools
}

/// An old folder's rules must keep working through the marker's last
/// day, so the user has time to adopt them. `run_rules_on` runs on
/// 2026-11-20, the marker's date here.
#[test]
fn marker_keeps_rules_live_through_its_date() {
    let test_tools = make_marked_folder("2026-11-20");

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            DAY_RULE,
            WEEK_RULE,
            "2 live rules, 0 ended",
            "2 unapproved rules stay live through 2026-11-20; run hub rules adopt",
        ]
    );
}

/// A marker past its date must not keep lines without a hash live, or
/// a hub could write rules by hand in an old folder for good.
/// `run_rules_on` runs on 2026-11-20, the day after the marker's date here.
#[test]
fn marker_leaves_lines_unapproved_after_date() {
    let test_tools = make_marked_folder("2026-11-19");

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            "Unapproved",
            DAY_RULE,
            WEEK_RULE,
            "0 live rules, 0 ended",
            "unapproved rules stopped counting after 2026-11-19; run hub rules adopt",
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

/// The line the stand-in `request` writes to standard error.
const WAITING_LINE: &str = "request: waiting\n";

/// A stand-in `request` in `folder`. It saves its arguments
/// and request file in the folder it runs in, writes `WAITING_LINE` to
/// standard error as the real one writes its status, then exits 3.
/// The request file is its last argument, and `args.txt` gets the rest.
fn write_fake_request_approval(folder: &Path) {
    let script = folder.join("request");
    fs::write(
        &script,
        "#!/bin/sh\n\
         args=\n\
         while [ $# -gt 1 ]; do args=\"$args $1\"; shift; done\n\
         echo \"${args# }\" > args.txt\n\
         cp \"$1\" request.json\n\
         echo 'request: waiting' >&2\n\
         exit 3\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The built `hub`, run with only the variables it needs. The test
/// folder is first on `PATH`, so a stand-in `request` written
/// there is the one `hub` runs. `hub` cannot reach a running Herdr,
/// since `HERDR_SOCKET_PATH` names a socket that does not exist.
fn make_hub_command(test_tools: &TestTools) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hub"));
    command
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", test_tools.path().display()),
        )
        .env("HOME", test_tools.path())
        .env("HERDR_SOCKET_PATH", test_tools.path().join("herdr.sock"));
    command
}

/// The caller acts on the exit code of `request` and reads its
/// lines, so `hub` must exit with that code and add no line of its own
/// to standard error.
#[test]
fn rules_propose_passes_exit_code_and_messages() {
    let test_tools = TestTools::new();
    write_fake_request_approval(test_tools.path());
    let file = test_tools.path().join("proposal.txt");
    fs::write(&file, "- new rule\n").unwrap();

    let output = make_hub_command(&test_tools)
        .args(["rules", "propose", "--run"])
        .args([&test_tools.run_path(), &file])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&output.stderr), WAITING_LINE);
}

/// The user approves exactly the lines `request` gets. Propose
/// must run it in the run folder and send it FILE's `was: ` lines as
/// rules to remove and the other lines as new rules.
#[test]
fn rules_propose_sends_old_and_new_lines() {
    let test_tools = TestTools::new();
    write_fake_request_approval(test_tools.path());
    let file = test_tools.path().join("proposal.txt");
    fs::write(&file, format!("was: {WEEK_RULE}\n{DAY_RULE}\n")).unwrap();
    let run = test_tools.run_path();

    make_hub_command(&test_tools)
        .args(["rules", "propose", "--change", "--run"])
        .args([&run, &file])
        .output()
        .unwrap();

    let request = fs::read_to_string(run.join("request.json")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&request).unwrap(),
        json!({"add": [DAY_RULE], "remove": [WEEK_RULE], "adopt": []})
    );
}

/// The flag picks the action sent to `request`. With a wrong
/// action, `hub approval` refuses the request, since the kinds
/// of lines no longer match the action.
#[test]
fn rules_propose_flags_pick_request_action() {
    let test_tools = TestTools::new();
    write_fake_request_approval(test_tools.path());
    let file = test_tools.path().join("proposal.txt");
    fs::write(&file, "- new rule\n").unwrap();
    let run = test_tools.run_path();
    let cases: [(&[&str], &str); 3] = [
        (&[], "hub-rules add-rules\n"),
        (&["--change"], "hub-rules change-rules\n"),
        (&["--end"], "hub-rules end-rules\n"),
    ];

    for (flags, sent) in cases {
        make_hub_command(&test_tools)
            .args(["rules", "propose"])
            .args(flags)
            .arg("--run")
            .args([&run, &file])
            .output()
            .unwrap();

        let args = fs::read_to_string(run.join("args.txt")).unwrap();
        assert_eq!(args, sent, "{flags:?}");
    }
}

/// After its run fails and changes nothing, `request` asks again only
/// when `--retry` comes before the tool's name. If `hub` dropped the flag,
/// a hub could not ask again for the same lines until the request expires.
#[test]
fn rules_retry_flag_reaches_request() {
    let test_tools = TestTools::new();
    write_fake_request_approval(test_tools.path());
    let run = test_tools.run_path();
    fs::write(run.join("rules.md"), "- hand-written rule\n").unwrap();
    let file = test_tools.path().join("proposal.txt");
    fs::write(&file, "- new rule\n").unwrap();
    let file = file.to_str().unwrap();
    let cases: [(&[&str], &str); 2] = [
        (
            &["propose", "--retry", file],
            "--retry hub-rules add-rules\n",
        ),
        (&["adopt", "--retry"], "--retry hub-rules adopt-rules\n"),
    ];

    for (step, sent) in cases {
        make_hub_command(&test_tools)
            .arg("rules")
            .args(step)
            .arg("--run")
            .arg(&run)
            .output()
            .unwrap();

        let args = fs::read_to_string(run.join("args.txt")).unwrap();
        assert_eq!(args, sent, "{step:?}");
    }
}

/// `hub rules prune` must reach prune, not the plain listing, or ended
/// rules never leave `rules.md`.
#[test]
fn rules_prune_command_moves_ended_rules() {
    let test_tools = TestTools::new();
    let run = test_tools.run_path();
    // The built `hub` reads the real clock, so the end is long past.
    let ended_rule = "- demo tracker stays read-only (until: 2000-01-01)";
    call_adapter(
        &run,
        Run,
        "add-rules",
        json!({"add": [DAY_RULE, ended_rule]}),
    );

    let output = make_hub_command(&test_tools)
        .args(["rules", "prune", "--run"])
        .arg(&run)
        .output()
        .unwrap();

    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "moved 1 ended rules to rules-archive.md; 1 live rules left\n"
    );
}

/// Adopt asks only for lines with no hash, ended ones too. Asking again
/// for an approved line would put it before the user on every adopt. A
/// line with no `- ` is asked for too, or an old bare `--model` line
/// could never be adopted.
#[test]
fn rules_adopt_asks_for_each_unhashed_line() {
    let test_tools = TestTools::new();
    write_fake_request_approval(test_tools.path());
    let run = test_tools.run_path();
    let ended_rule = "- ended hand-written rule (until: 2000-01-01)";
    let rules = format!("# Rules\n{DAY_RULE}\n{HAND_RULE}\n{BARE_RULE}\n{ended_rule}\n");
    fs::write(run.join("rules.md"), rules).unwrap();
    approve_rules(&run, &[DAY_RULE]);

    make_hub_command(&test_tools)
        .args(["rules", "adopt", "--run"])
        .arg(&run)
        .output()
        .unwrap();

    let request = fs::read_to_string(run.join("request.json")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&request).unwrap(),
        json!({"add": [], "remove": [], "adopt": [HAND_RULE, BARE_RULE, ended_rule]})
    );
}

/// Prepare refuses proposed lines that run could not write exactly as the
/// card shows them. Without the refusal, the user's yes could fail in run.
/// Run could also write two rules where the card marked one, write a new
/// rule that lacks the leading `- `, or record a hash for an add line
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
            "new line lacks the leading dash",
            "add-rules",
            json!({"add": ["keep app logs"]}),
            "'keep app logs' does not start with '- ', which each new rule needs".to_owned(),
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
/// without `+`, would show a different change.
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

/// Once adopted, the lines stay live by their hashes. A marker left
/// behind would keep later hand-written lines live until its date.
#[test]
fn adopt_run_removes_marker() {
    let test_tools = make_marked_folder("2026-11-20");
    let folder = test_tools.run_path();

    let adopt = json!({"adopt": [DAY_RULE, WEEK_RULE]});
    let reply = call_adapter(&folder, Run, "adopt-rules", adopt);

    assert_eq!(reply["exit"], 0);
    assert!(!folder.join("rules-adopt-pending").exists());
}

/// Approving a new rule must leave the adopt marker, or an old
/// folder's rules that are not yet adopted would stop counting.
#[test]
fn add_run_keeps_old_lines_live() {
    let test_tools = make_marked_folder("2099-01-01");
    let folder = test_tools.run_path();
    call_adapter(&folder, Run, "add-rules", json!({"add": ["- new rule"]}));

    let lines = run_rules_on(&test_tools, false);

    assert!(
        lines.contains(&"3 live rules, 0 ended".to_owned()),
        "{lines:?}"
    );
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

/// Prune rewrites `rules.md`. Dropping a line without a hash there would
/// delete a rule the user can still adopt.
#[test]
fn prune_keeps_unapproved_lines() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    let ended = "- keep app logs (until: 2026-11-19)";
    fs::write(folder.join("rules.md"), format!("{ended}\n{HAND_RULE}\n")).unwrap();
    approve_rules(&folder, &[ended]);

    run_rules_on(&test_tools, true);

    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("{HAND_RULE}\n"));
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

/// The next hub follows the carried rules without asking the user. So
/// carry must copy only live rules the user approved, and record the
/// folder each came from. `--from` must name the folder carry reads, or
/// carry would write the new folder's rules into the old one.
#[test]
fn rules_carry_copies_only_approved_live_rules() {
    let test_tools = TestTools::new();
    let new = test_tools.run_path();
    let old = test_tools.path().join("old-run");
    fs::create_dir(&old).unwrap();
    let night_rule = "- app may restart at night";
    // The built `hub` reads the real clock, so the end is long past.
    let ended_rule = "- demo tracker stays read-only (until: 2000-01-01)";
    call_adapter(
        &old,
        Run,
        "add-rules",
        json!({"add": [DAY_RULE, night_rule, ended_rule]}),
    );
    let old_rules = format!("{DAY_RULE}\n{night_rule}\n{ended_rule}\n- hand-written rule\n");
    fs::write(old.join("rules.md"), old_rules).unwrap();

    let output = make_hub_command(&test_tools)
        .args(["rules", "carry", "--from"])
        .arg(&old)
        .arg("--run")
        .arg(&new)
        .output()
        .unwrap();

    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "carried 2 approved live rules; left out 1 without approval\n"
    );
    assert_eq!(
        fs::read_to_string(new.join("rules.md")).unwrap(),
        format!("{DAY_RULE}\n{night_rule}\n")
    );
    assert_eq!(
        read_approved(&new)["lines"][DAY_HASH],
        json!({"request": "req-1", "approved": "2026-12-01", "from": old})
    );
}

/// The new hub may already have rules of its own. Carry must keep
/// them, and add only the lines and approvals the new folder lacks.
#[test]
fn rules_carry_keeps_new_folder_rules() {
    let test_tools = TestTools::new();
    let new = test_tools.run_path();
    call_adapter(&new, Run, "add-rules", json!({"add": [WEEK_RULE]}));
    // The new folder's `rules.md` already holds `DAY_RULE` without its
    // hash, and the file's last line has no newline.
    fs::write(new.join("rules.md"), format!("{WEEK_RULE}\n{DAY_RULE}")).unwrap();
    let old = test_tools.path().join("old-run");
    fs::create_dir(&old).unwrap();
    let night_rule = "- app may restart at night";
    call_adapter(
        &old,
        Run,
        "add-rules",
        json!({"add": [DAY_RULE, night_rule]}),
    );

    run_rules_carry(
        &test_tools.tools(),
        &RunFolder::open(&old).unwrap(),
        &test_tools.run(),
        date(2026, 12, 2),
    )
    .unwrap();

    assert_eq!(
        fs::read_to_string(new.join("rules.md")).unwrap(),
        format!("{WEEK_RULE}\n{DAY_RULE}\n{night_rule}\n")
    );
    let approved = read_approved(&new);
    assert_eq!(approved["lines"].as_object().unwrap().len(), 3);
}

/// Carry locks both folders. Without the refusal, a `--from` that names
/// the run folder would wait on its own lock and never return.
#[test]
fn rules_carry_refuses_own_run_folder() {
    let test_tools = TestTools::new();

    let result = run_rules_carry(
        &test_tools.tools(),
        &test_tools.run(),
        &test_tools.run(),
        date(2026, 12, 2),
    );

    assert!(matches!(result, Err(HubError::Usage(_))));
}

/// An old folder can hold a bare `--model` line the user adopted. Carry
/// must copy it, or the next hub has no model and `hub handoff` stops.
#[test]
fn carry_copies_adopted_bare_model_line() {
    let test_tools = TestTools::new();
    let old = test_tools.path().join("old-run");
    fs::create_dir(&old).unwrap();
    let model_line = "--model 'claude-code/claude-opus-5-5'";
    fs::write(old.join("rules.md"), format!("{model_line}\n")).unwrap();
    approve_rules(&old, &[model_line]);

    run_rules_carry(
        &test_tools.tools(),
        &RunFolder::open(&old).unwrap(),
        &test_tools.run(),
        date(2026, 12, 2),
    )
    .unwrap();

    assert_eq!(
        fs::read_to_string(test_tools.run_path().join("rules.md")).unwrap(),
        format!("{model_line}\n")
    );
}
