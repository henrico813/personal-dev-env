//! Tests of `hub rules`.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use hub::decisions::adapters::AdapterStep::Run;
use hub::decisions::rules::{RuleChange, run_rule_change, run_rules};
use hub::external::cards::Stage;
use hub::external::herdr::AgentStatus;
use hub::shared::HubError;
use hub::shared::run_folder::RunFolder;
use jiff::civil::date;
use serde_json::{Value, json};

use crate::commands::decisions::{
    DAY_RULE, HOUR_RULE, WEEK_RULE, approve_change, call_adapter, make_hub_folder,
};
use crate::common::{TestTools, approve_rules};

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
/// makes it break one the user still wants. `change` and `end` take the
/// numbers, so only live rules count and a heading gets none.
#[test]
fn run_rules_prints_only_rules_not_ended() {
    let test_tools = make_rules_tools();

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            "# Rules",
            "1. untagged rule",
            "2. lasting rule (until: never)",
            "3. dated rule, last day (until: 2026-11-20)",
            "4. open pull request rule (until: pr example/demo#40 merged)",
            "5. active card rule (until: card DEMO-KB-008 done)",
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
            "1. typo rule (until: tomorow)",
            "1 live rules, 0 ended",
            "unchecked, unknown end 'tomorow': - typo rule (until: tomorow)",
        ]
    );
}

/// A rule the user never approved, written into `rules.md` by hand.
const HAND_RULE: &str = "- hand-written rule";

/// A hub follows only the rules the user approved. A hand-written line
/// counted as live would let a hub give itself rules, and a number
/// for it would let `change` and `end` take it without a yes.
#[test]
fn run_rules_lists_hand_written_lines_unapproved() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(
        folder.join("rules.md"),
        format!("# Rules\n{DAY_RULE}\n{HAND_RULE}\n"),
    )
    .unwrap();
    approve_rules(&folder, &[DAY_RULE]);

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            "# Rules",
            "1. keep app logs for a day",
            "Unapproved",
            HAND_RULE,
            "1 live rules, 0 ended",
        ]
    );
}

/// An unapproved rule between two approved ones must not take a
/// number, or `change 2` would name the wrong rule. The approved
/// rules keep their file-order numbers.
#[test]
fn run_rules_numbers_skip_unapproved_rules() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(
        folder.join("rules.md"),
        format!("{DAY_RULE}\n{HAND_RULE}\n{WEEK_RULE}\n"),
    )
    .unwrap();
    approve_rules(&folder, &[DAY_RULE, WEEK_RULE]);

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            "1. keep app logs for a day",
            "2. keep app logs for a week",
            "Unapproved",
            HAND_RULE,
            "2 live rules, 0 ended",
        ]
    );
}

/// `change` and `end` take the numbers `hub rules` prints, so an
/// unapproved rule between two approved ones must not shift them.
#[test]
fn rules_end_numbers_skip_unapproved_rules() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    write_rules(&folder, &[DAY_RULE, HAND_RULE, WEEK_RULE]);
    approve_rules(&folder, &[DAY_RULE, WEEK_RULE]);

    let output = run_hub_rules(&test_tools, &folder, &["end", "2"]);

    assert_eq!(
        read_stdout(&output),
        "rule 2 is: keep app logs for a week\n"
    );
    assert_eq!(
        read_saved_json(&folder, "request.json")["remove"],
        json!([WEEK_RULE])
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
/// day, so the user has time to approve them. The warning counts only
/// the rules that still need a yes. `run_rules_on` runs on 2026-11-20,
/// the marker's date here.
#[test]
fn marker_keeps_rules_live_through_its_date() {
    let test_tools = make_marked_folder("2026-11-20");
    approve_rules(&test_tools.run_path(), &[DAY_RULE]);

    let lines = run_rules_on(&test_tools, false);

    assert_eq!(
        lines,
        [
            "1. keep app logs for a day",
            "2. keep app logs for a week",
            "2 live rules, 0 ended",
            "1 unapproved rule stays live through 2026-11-20; run hub rules import",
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
            "unapproved rules stopped counting after 2026-11-19; run hub rules import",
        ]
    );
}

/// A damaged `rules-adopt-pending` stops every rules command and `hub
/// handoff`, since hub cannot tell whether the rules stay live. The
/// error must name the file and the steps that clear it, or the agent
/// has no way forward.
#[test]
fn damaged_marker_error_names_next_step() {
    let test_tools = TestTools::new();
    let folder = test_tools.run_path();
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    fs::write(folder.join("rules-adopt-pending"), "not json").unwrap();

    let result = run_rules(
        &test_tools.tools(),
        &test_tools.run(),
        date(2026, 11, 20),
        false,
    );

    let Err(HubError::Usage(message)) = result else {
        panic!(
            "want a usage error, got {:?}",
            result.map(|outcome| outcome.lines)
        );
    };
    assert!(message.starts_with("rules-adopt-pending in "), "{message}");
    assert!(
        message.ends_with(
            "Ask the user to delete that file. Then run hub rules import, which asks \
             the user to approve those rules."
        ),
        "{message}"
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

/// Approves each line of `rules.md` through `hub approval`, so the
/// rules count as live. The lines must already be in `rules.md`.
fn approve_lines(folder: &Path, lines: &[&str]) {
    let adopt = json!({"adopt": lines});
    let reply = approve_change(folder, "adopt-rules", adopt);
    assert_eq!(reply["exit"], 0, "{reply}");
}

/// Prune rewrites `rules.md`. Dropping a line without a hash there would
/// delete a rule the user can still approve.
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

/// Prune opens the archive and the lock file without following a link, as
/// run does. If it followed one, an ended rule would land in a file outside
/// the run folder, or a lock file would be made there.
#[test]
fn run_rules_prune_follows_no_link() {
    for name in ["rules-archive.md", "rules.md.lock"] {
        let test_tools = TestTools::new();
        let folder = test_tools.run_path();
        let rules = "- keep app logs (until: 2026-11-19)\n";
        fs::write(folder.join("rules.md"), rules).unwrap();
        let target = test_tools.path().join("outside.md");
        symlink(&target, folder.join(name)).unwrap();

        let pruned = run_rules(
            &test_tools.tools(),
            &test_tools.run(),
            date(2026, 11, 20),
            true,
        );

        assert!(pruned.is_err(), "{name}");
        assert!(!target.exists(), "{name}");
        let kept = fs::read_to_string(folder.join("rules.md")).unwrap();
        assert_eq!(kept, rules, "{name}");
    }
}

/// Makes an empty run folder where the built `hub` looks for run folders,
/// `.local/state` under the test's home folder. Returns its resolved path.
fn make_home_hub_folder(test_tools: &TestTools, name: &str) -> PathBuf {
    let runs_folder = test_tools.path().join(".local/state");
    fs::create_dir_all(&runs_folder).unwrap();
    let folder = runs_folder.join(format!("herdr-hub.{name}"));
    fs::create_dir(&folder).unwrap();
    fs::canonicalize(folder).unwrap()
}

/// Makes a run folder as `make_home_hub_folder` does, with `rules.md`
/// holding one line for each of `rules`, each rule approved, so
/// `change` and `end` can take its number. A test that needs
/// unapproved rules writes `rules.md` itself.
fn make_rules_folder(test_tools: &TestTools, rules: &[&str]) -> PathBuf {
    let folder = make_home_hub_folder(test_tools, "rules");
    write_rules(&folder, rules);
    let rule_lines: Vec<&str> = rules
        .iter()
        .copied()
        .filter(|line| line.starts_with("- "))
        .collect();
    if !rule_lines.is_empty() {
        approve_lines(&folder, &rule_lines);
    }
    folder
}

/// Replaces `rules.md` in the run folder at `folder` with one line for each
/// of `rules`, as a hand edit or another agent's approved change does.
fn write_rules(folder: &Path, rules: &[&str]) {
    let text: String = rules.iter().map(|rule| format!("{rule}\n")).collect();
    fs::write(folder.join("rules.md"), text).unwrap();
}

/// A stand-in for pdev's `request`. It saves what hub handed it in the run
/// folder (`args.txt`, `request.json`), runs `hub approval prepare` on it
/// into `prepared.json`, and exits 3 for no answer yet, or 2 after a refusal.
/// The `set_request_*` helpers change what it prints and how it exits.
fn write_fake_request(test_tools: &TestTools) -> PathBuf {
    let script = test_tools.path().join("request");
    let text = "#!/bin/sh\n\
         here=$(dirname \"$0\")\n\
         args=\n\
         while [ $# -gt 1 ]; do args=\"$args $1\"; tool=$action; action=$1; shift; done\n\
         echo \"${args# }\" > args.txt\n\
         cat \"$1\" > request.json\n\
         printf '{\"protocol\":1,\"tool\":\"%s\",\"action\":\"%s\",\"directory\":\"%s\",\"input\":%s}' \
         \"$tool\" \"$action\" \"$PWD\" \"$(cat request.json)\" | \"HUB\" approval prepare > prepared.json\n\
         if [ -f \"$here/request-complaint\" ]; then cat \"$here/request-complaint\" >&2;\n\
         else echo 'request: waiting' >&2; fi\n\
         if [ -f \"$here/request-output\" ]; then cat \"$here/request-output\"; fi\n\
         if [ -f \"$here/request-kills-hub\" ]; then kill -KILL $PPID; fi\n\
         if [ -f \"$here/request-kills-itself\" ]; then kill -KILL $$; fi\n\
         if [ -f \"$here/request-exit\" ]; then exit \"$(cat \"$here/request-exit\")\"; fi\n\
         if grep -q '\"refused\"' prepared.json; then exit 2; fi\n\
         exit 3\n"
        .replace("HUB", env!("CARGO_BIN_EXE_hub"));
    fs::write(&script, text).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

/// Makes the stand-in `request` print `output` and exit with `code` from now
/// on, as the real one does once a request has an answer.
fn set_request_answer(test_tools: &TestTools, code: u8, output: &str) {
    fs::write(test_tools.path().join("request-exit"), code.to_string()).unwrap();
    fs::write(test_tools.path().join("request-output"), output).unwrap();
}

/// Makes the stand-in `request` give no answer again, as the real one does
/// for a request it has not seen.
fn clear_request_answer(test_tools: &TestTools) {
    for name in ["request-exit", "request-output"] {
        let _ = fs::remove_file(test_tools.path().join(name));
    }
}

/// Makes the stand-in `request` print `complaint` on its standard error,
/// where the real one names the request's ID and a failed phone question.
fn set_request_complaint(test_tools: &TestTools, complaint: &str) {
    fs::write(test_tools.path().join("request-complaint"), complaint).unwrap();
}

/// Makes the stand-in `request` send a kill signal before it exits, to
/// `itself` or to the `hub` that started it, until the returned file is
/// removed.
fn set_request_kill(test_tools: &TestTools, target: &str) -> PathBuf {
    let marker = test_tools.path().join(format!("request-kills-{target}"));
    fs::write(&marker, "").unwrap();
    marker
}

/// Runs the built `hub rules` with `args` for the run folder at `folder`,
/// with only the variables it needs. The test folder is the home folder and
/// is first on `PATH`, so the stand-in `request` written there is the one
/// `hub` runs. `hub` runs outside Herdr, so it finds no agent name and no
/// popup opens.
fn run_hub_rules(test_tools: &TestTools, folder: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hub"))
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", test_tools.path().display()),
        )
        .env("HOME", test_tools.path())
        .env("HERDR_SOCKET_PATH", test_tools.path().join("herdr.sock"))
        .arg("rules")
        .args(args)
        .arg("--run")
        .arg(folder)
        .output()
        .unwrap()
}

/// Reads a JSON file the stand-in `request` saved in the run folder at
/// `folder`, such as `prepared.json`.
fn read_saved_json(folder: &Path, name: &str) -> Value {
    let text = fs::read_to_string(folder.join(name)).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Reads what the stand-in `request` last got as its request file. The real
/// one finds a saved request by that file's bytes.
fn read_filed(folder: &Path) -> Value {
    read_saved_json(folder, "request.json")
}

/// Says yes to the change the stand-in `request` last prepared in `folder`,
/// by sending its payload to run as the real one does. Returns the diff the
/// card showed, which is the card's full text after its first line, and the
/// line run printed after its write, which the real one prints in turn.
fn approve_and_read_card(folder: &Path, action: &str) -> (String, String) {
    let prepared = read_saved_json(folder, "prepared.json");
    assert_eq!(prepared.get("refused"), None, "prepare refused {action}");
    let ran = call_adapter(folder, Run, action, prepared["payload"].clone());
    assert_eq!(ran["exit"], 0, "run failed for {action}: {ran}");
    let full = prepared["card"]["full"].as_str().unwrap();
    let diff = full.split_once('\n').unwrap().1.to_owned();
    (diff, ran["output"].as_str().unwrap().to_owned())
}

/// Returns the standard output of a `hub` run as text.
fn read_stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Returns the standard error of a `hub` run as text.
fn read_stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Tells whether a line that `hub` printed names the approval program or the
/// tool name it knows the rules by. An agent uses neither.
fn names_approval_program(text: &str) -> bool {
    text.contains("request") || text.contains("hub-rules")
}

/// The user approves the card, so the line `hub rules add` shows there must
/// be the line written after the yes, with the `- ` the agent left out.
#[test]
fn rules_add_writes_line_card_shows() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");

    let output = run_hub_rules(&test_tools, &folder, &["add", "keep app logs for a day"]);
    let (shown, _) = approve_and_read_card(&folder, "add-rules");

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(shown, format!("+{DAY_RULE}"));
    assert_eq!(
        fs::read_to_string(folder.join("rules.md")).unwrap(),
        format!("{DAY_RULE}\n")
    );
}

/// `hub rules change N` must show the user the rule that N names and the new
/// text, and the yes must replace exactly that rule. The agent reads which
/// rule N named before the user is asked. The old line goes to the archive,
/// where `hub rules import` reads that the user changed it.
#[test]
fn rules_change_replaces_rule_card_shows() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);

    let output = run_hub_rules(
        &test_tools,
        &folder,
        &["change", "2", "keep app logs for an hour"],
    );
    let (shown, written_line) = approve_and_read_card(&folder, "change-rules");

    assert_eq!(
        read_stdout(&output),
        "rule 2 is: keep app logs for a week\n"
    );
    assert_eq!(shown, format!("-{WEEK_RULE}\n+{HOUR_RULE}"));
    assert_eq!(written_line, "approved; replaced 1 line in rules.md");
    assert_eq!(
        fs::read_to_string(folder.join("rules.md")).unwrap(),
        format!("{DAY_RULE}\n{HOUR_RULE}\n")
    );
    assert_eq!(
        fs::read_to_string(folder.join("rules-archive.md")).unwrap(),
        format!("{WEEK_RULE}\n")
    );
}

/// `hub rules end N` must show the user the rule that N names, and the yes
/// must move exactly that rule to the archive.
#[test]
fn rules_end_archives_rule_card_shows() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);

    let output = run_hub_rules(&test_tools, &folder, &["end", "1"]);
    let (shown, _) = approve_and_read_card(&folder, "end-rules");

    assert_eq!(read_stdout(&output), "rule 1 is: keep app logs for a day\n");
    assert_eq!(shown, format!("-{DAY_RULE}"));
    assert_eq!(
        fs::read_to_string(folder.join("rules.md")).unwrap(),
        format!("{WEEK_RULE}\n")
    );
    assert_eq!(
        fs::read_to_string(folder.join("rules-archive.md")).unwrap(),
        format!("{DAY_RULE}\n")
    );
}

/// A number counts live rules only, as the list of `hub rules` does. A
/// number that counted an ended rule or a heading would ask the user to end
/// another rule than the list shows.
#[test]
fn rules_end_number_counts_live_rules() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    // The built `hub` reads the real clock, so the end is long past.
    let ended_rule = "- demo tracker stays read-only (until: 2000-01-01)";
    let folder = make_rules_folder(&test_tools, &["# Rules", ended_rule, DAY_RULE, WEEK_RULE]);

    let output = run_hub_rules(&test_tools, &folder, &["end", "2"]);

    assert_eq!(
        read_stdout(&output),
        "rule 2 is: keep app logs for a week\n"
    );
    assert_eq!(
        read_saved_json(&folder, "request.json")["remove"],
        json!([WEEK_RULE])
    );
}

/// A number that names no live rule, or text that is no number, must ask the
/// user nothing. The refusal sends the agent to `hub rules`, where it reads
/// which numbers exist.
#[test]
fn rules_end_refuses_number_without_live_rule() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
    let cases: [(&[&str], &str); 3] = [
        (&["end", "3"], "lists 2 live rules"),
        (&["end", "0"], "lists 2 live rules"),
        (&["end", "two"], "'two' is not a rule's number"),
    ];

    for (args, reason) in cases {
        let output = run_hub_rules(&test_tools, &folder, args);

        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(stderr.contains(reason), "{args:?}: {stderr}");
        assert!(
            stderr.contains("Run hub rules to read the numbers."),
            "{args:?}: {stderr}"
        );
        assert!(!folder.join("args.txt").exists(), "{args:?}");
    }
}

/// A rule's text has one form, with no leading `- ` and no leading space.
/// Taking both forms would write `- - text` for an agent that copies a line
/// of `rules.md`. The refusal must show the right form and ask the user
/// nothing.
#[test]
fn rules_add_refuses_text_of_wrong_form() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);
    let cases: [&[&str]; 5] = [
        &["add", "- keep app logs"],
        &["add", ""],
        &["add", "  "],
        &["add", " keep app logs"],
        &["change", "1", "- keep app logs"],
    ];

    for args in cases {
        let output = run_hub_rules(&test_tools, &folder, args);

        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            stderr.contains("hub rules add \"keep app logs for a day\""),
            "{args:?}: {stderr}"
        );
        assert!(!folder.join("args.txt").exists(), "{args:?}");
    }
}

/// Each change that `hub approval prepare` refuses must be refused before the
/// user is asked, with exit 2 and a next step for a `hub rules` command. An
/// agent must never be told to run the approval program itself.
#[test]
fn rules_commands_refuse_what_prepare_refuses() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    let accent_rule = "- caf\u{e9} stays open";
    // The built `hub` reads the real clock, so the end is long past.
    let ended_rule = "- demo tracker stays read-only (until: 2000-01-01)";
    write_rules(
        &folder,
        &[DAY_RULE, accent_rule, WEEK_RULE, WEEK_RULE, ended_rule],
    );
    approve_rules(&folder, &[DAY_RULE, accent_rule, WEEK_RULE, ended_rule]);
    let long_folder = make_home_hub_folder(&test_tools, "a-name-of-over-28-characters");
    let elsewhere = make_hub_folder(&test_tools, "elsewhere");
    let link = folder.with_file_name("herdr-hub.link");
    symlink(&elsewhere, &link).unwrap();
    let linked_file = make_home_hub_folder(&test_tools, "linked-file");
    symlink(elsewhere.join("rules.md"), linked_file.join("rules.md")).unwrap();
    let linked_asks = make_home_hub_folder(&test_tools, "linked-asks");
    symlink(
        elsewhere.join("asks.json"),
        linked_asks.join("rules-waiting.json"),
    )
    .unwrap();
    let twice = make_home_hub_folder(&test_tools, "twice");
    write_rules(&twice, &[WEEK_RULE, WEEK_RULE]);
    // Hub never approves the accent line, so only an unapproved copy of
    // it reaches import.
    let unapproved = make_home_hub_folder(&test_tools, "unapproved");
    write_rules(&unapproved, &[accent_rule, HAND_RULE]);
    let damaged = make_home_hub_folder(&test_tools, "damaged");
    fs::write(damaged.join("rules-approved.json"), "not json").unwrap();
    let run_again = "Then run this command again.";
    let name_folder = "Use the hub's run folder, which hub rules takes with --run.";
    let name_old_folder = "Name an old hub's run folder after hub rules import.";
    let cases: [(&Path, &[&str], &str, &str); 17] = [
        (&unapproved, &["import"], "holds U+00E9", run_again),
        // Each rule here is approved, so import checks no line, not even
        // the one held twice.
        (
            &folder,
            &["import"],
            "every rule in rules.md has the user's approval",
            "Run hub rules to read the rules.",
        ),
        (&twice, &["import"], "2 times", run_again),
        (
            &folder,
            &["import", elsewhere.to_str().unwrap()],
            "is no hub run folder",
            name_old_folder,
        ),
        (
            &folder,
            &["import", linked_file.to_str().unwrap()],
            "rules.md in",
            run_again,
        ),
        (
            &folder,
            &["add", "keep\tapp logs"],
            "holds U+0009",
            "plain ASCII characters only.",
        ),
        (
            &folder,
            &["add", "keep app logs "],
            "ends in a space",
            "Write the line without it.",
        ),
        (
            &folder,
            &["add", "keep app logs for a day"],
            "already holds 'keep app logs for a day' as live rule 1, so there is nothing to add",
            "run hub rules change 1 with the new text.",
        ),
        (
            &folder,
            &["add", "demo tracker stays read-only (until: 2000-01-01)"],
            "as a rule that ended and is not pruned yet, so hub rules does not list it",
            "add it with another end tag or with none.",
        ),
        (
            &unapproved,
            &["add", "hand-written rule"],
            "already holds 'hand-written rule' with no approval from the user",
            "run hub rules import.",
        ),
        (&folder, &["end", "2"], "holds U+00E9", run_again),
        (&folder, &["end", "3"], "2 times", run_again),
        (
            &link,
            &["add", "new rule"],
            "is no hub run folder",
            name_folder,
        ),
        (
            &long_folder,
            &["add", "new rule"],
            "38 characters long",
            "shorter name.",
        ),
        (&linked_file, &["add", "new rule"], "rules.md in", run_again),
        (
            &linked_asks,
            &["add", "new rule"],
            "rules-waiting.json in",
            run_again,
        ),
        (&damaged, &["add", "new rule"], "is damaged", run_again),
    ];

    for (run, args, reason, next_step) in cases {
        let output = run_hub_rules(&test_tools, run, args);

        let case_name = format!("{args:?} in {run:?}");
        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{case_name}");
        assert!(stderr.starts_with("hub: "), "{case_name}: {stderr}");
        assert!(stderr.contains(reason), "{case_name}: {stderr}");
        assert!(
            stderr.trim_end().ends_with(next_step),
            "{case_name}: {stderr}"
        );
        assert!(!names_approval_program(&stderr), "{case_name}: {stderr}");
        assert!(!run.join("args.txt").exists(), "{case_name}");
        assert!(!elsewhere.join("asks.json").exists(), "{case_name}");
    }
}

/// The agent acts on the exit code and reads one line of `hub`. Each answer
/// must keep its own code and name its own next step. The hints the approval
/// program words for its own caller, and its name, must not reach the agent.
#[test]
fn rules_add_exit_code_names_next_step() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    let program_text = "rules.md changed since the request; ask again";
    set_request_complaint(&test_tools, &format!("request: {program_text}\n"));
    let cases = [
        (
            1,
            "the approval program failed with exit 1, and this run changed no rule. Ask \
             the user to run pde-installer install. Then run this same command again.",
        ),
        (
            2,
            "the user was not asked and no rule changed. The installed hub may differ \
             from this one. Ask the user to run pde-installer install.",
        ),
        (
            3,
            "has not answered yet. Nothing changes until the user says yes. Run this \
             same command again later to read the answer. If no popup or phone \
             question reached the user, tell them that a change to the hub's rules \
             waits for an answer.",
        ),
        (
            4,
            "the user said no, so no rule changed. Run the command again only when the \
             user asks for the change.",
        ),
        (
            5,
            "the user said yes, but the write failed and changed no file. Run hub rules \
             to read the rules as they are now. To ask again, run this command with \
             --retry.",
        ),
        (
            6,
            "the write was cut off, so rules.md and rules-archive.md may be half \
             changed, and rules-approved.json may lack the approval of a rule. Ask the \
             user to check both files by hand. Then run hub rules import with no RUN, \
             which asks about each rule with no approval.",
        ),
    ];

    for (code, next_step) in cases {
        set_request_answer(&test_tools, code, program_text);

        // Each code gets its own rule, so no case reads an earlier case's ask.
        let rule = format!("new rule {code}");
        let output = run_hub_rules(&test_tools, &folder, &["add", &rule]);

        let stderr = read_stderr(&output);
        let has_one_line = stderr.lines().count() == 1;
        assert_eq!(output.status.code(), Some(i32::from(code)), "exit {code}");
        assert!(stderr.starts_with("hub: "), "exit {code}: {stderr}");
        assert!(stderr.contains(next_step), "exit {code}: {stderr}");
        assert!(has_one_line, "exit {code}: {stderr}");
        assert!(!names_approval_program(&stderr), "exit {code}: {stderr}");
        assert_eq!(read_stdout(&output), "", "exit {code}");
    }
}

/// An agent acts on the exit code, and the docs list exits 0 to 6. A code of
/// the approval program that names no answer, such as 7, must come out as
/// exit 1 with the line of a failed program, or the agent meets a code that
/// no table explains.
#[test]
fn rules_add_exits_1_on_unlisted_code() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    set_request_answer(&test_tools, 7, "");

    let output = run_hub_rules(&test_tools, &folder, &["add", "new rule"]);

    let stderr = read_stderr(&output);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr.contains("the approval program failed with exit 7"),
        "{stderr}"
    );
}

/// An agent takes exit 0 for a written change. A program that a signal
/// stopped, or one that ends with no line of the write, must not read as a
/// yes, or the agent would act on a rule that never changed.
#[test]
fn rules_add_needs_the_written_line() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    let approved_line = "approved; added 1 line to rules.md";
    let cases = [
        ("stopped by a signal", true, approved_line, "was stopped"),
        (
            "output of another program",
            false,
            "done",
            "ended without the result",
        ),
    ];

    for (case_name, is_killed, output_text, reason) in cases {
        set_request_answer(&test_tools, 0, output_text);
        let marker = is_killed.then(|| set_request_kill(&test_tools, "itself"));

        let output = run_hub_rules(&test_tools, &folder, &["add", case_name]);
        if let Some(marker) = marker {
            fs::remove_file(marker).unwrap();
        }

        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{case_name}");
        assert!(stderr.contains(reason), "{case_name}: {stderr}");
        assert!(!names_approval_program(&stderr), "{case_name}: {stderr}");
        assert_eq!(read_stdout(&output), "", "{case_name}");
    }
}

/// With no approval program installed, only the user can help. The line
/// must say so in words an agent can pass on, and must not name the program.
#[test]
fn rules_add_names_installer_without_program() {
    let test_tools = TestTools::new();
    let folder = make_home_hub_folder(&test_tools, "rules");

    let output = run_hub_rules(&test_tools, &folder, &["add", "new rule"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        read_stderr(&output),
        "hub: the approval program is not installed; ask the user to run pde-installer \
         install. Then run this same command again.\n"
    );
}

/// Hub cannot tell whether a popup or a phone question reached the user.
/// So while no answer is there, the agent must always read the command the
/// user answers with in a terminal, and that it never runs that command
/// itself. Otherwise a request that reached nobody would wait until it expires.
#[test]
fn rules_add_passes_on_terminal_answer() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    let id = "0123456789abcdef".repeat(4);
    let waiting = format!("request: still waiting for approval of {id}; it runs once approved\n");
    set_request_complaint(&test_tools, &waiting);

    let output = run_hub_rules(&test_tools, &folder, &["add", "short rule"]);

    let stderr = read_stderr(&output);
    let tell_user = format!(
        "Run this same command again later to read the answer. If no popup or phone \
         question reached the user, tell them to answer in a terminal with \
         pde-pr-approve {id}. Never run that command yourself, since only the user \
         answers."
    );
    assert_eq!(output.status.code(), Some(3));
    assert!(stderr.trim_end().ends_with(&tell_user), "{stderr}");
    assert!(!names_approval_program(&stderr), "{stderr}");
}

/// The approval program keeps a finished request for four hours and answers
/// the same bytes with its saved result. Each new ask must hand over bytes
/// of its own, or a rule added again after it ended would print `approved`
/// with no card and no write.
#[test]
fn rules_add_asks_anew_after_answer() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    let add_rule: &[&str] = &["add", "keep app logs for a day"];
    // The first ask gets a yes, and its rerun reads that answer.
    run_hub_rules(&test_tools, &folder, add_rule);
    let first_filed = read_filed(&folder);
    let (_, written_line) = approve_and_read_card(&folder, "add-rules");
    set_request_answer(&test_tools, 0, &written_line);
    run_hub_rules(&test_tools, &folder, add_rule);
    // The rule ends, and the stand-in knows no answer for other bytes.
    write_rules(&folder, &[]);
    clear_request_answer(&test_tools);

    let second = run_hub_rules(&test_tools, &folder, add_rule);
    let second_filed = read_filed(&folder);

    assert_eq!(second.status.code(), Some(3));
    assert_eq!(second_filed["add"], first_filed["add"]);
    assert_ne!(second_filed["ask"], first_filed["ask"]);
}

/// After a yes that comes late, the number of an `end` names another rule.
/// A rerun of the same command must read the answer for the rule it asked
/// about, and say which rule that was and which rule holds the number now.
/// Else the agent takes `approved` for the rule the list shows.
#[test]
fn rules_end_rerun_reads_first_answer() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
    // The first run gets no answer. Then the user says yes and the rule ends.
    run_hub_rules(&test_tools, &folder, &["end", "1"]);
    let first_filed = read_filed(&folder);
    let (_, written_line) = approve_and_read_card(&folder, "end-rules");
    set_request_answer(&test_tools, 0, &written_line);

    let rerun = run_hub_rules(&test_tools, &folder, &["end", "1"]);
    let rerun_filed = read_filed(&folder);

    assert_eq!(rerun.status.code(), Some(0));
    assert_eq!(rerun_filed, first_filed);
    assert_eq!(
        read_stdout(&rerun),
        "this is the answer to your earlier question about the rule: keep app logs for a day\n\
         rule 1 is now another rule: keep app logs for a week\n\
         approved; moved 1 line to rules-archive.md\n\
         The numbers of other rules may have changed. Run hub rules to read them.\n"
    );
}

/// After a yes that comes late, `rules.md` holds the added rule. A rerun of
/// the same `add` must read that answer, not refuse the rule as one that is
/// already there.
#[test]
fn rules_add_rerun_reads_first_answer() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    run_hub_rules(&test_tools, &folder, &["add", "keep app logs for a day"]);
    let (_, written_line) = approve_and_read_card(&folder, "add-rules");
    set_request_answer(&test_tools, 0, &written_line);

    let rerun = run_hub_rules(&test_tools, &folder, &["add", "keep app logs for a day"]);

    assert_eq!(rerun.status.code(), Some(0));
    assert_eq!(read_stdout(&rerun), "approved; added 1 line to rules.md\n");
}

/// Two `end` commands that wait at once are two asks. If the number were
/// left out of what an ask is found by, `end 2` would read the answer of
/// `end 1` and the agent would take it for rule 2.
#[test]
fn rules_end_numbers_are_separate_asks() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
    run_hub_rules(&test_tools, &folder, &["end", "1"]);

    let second = run_hub_rules(&test_tools, &folder, &["end", "2"]);

    assert_eq!(
        read_stdout(&second),
        "rule 2 is: keep app logs for a week\n"
    );
    assert_eq!(read_filed(&folder)["remove"], json!([WEEK_RULE]));
}

/// A command that is killed while it waits has already asked the user. Its
/// rerun must find that ask, or it would look the number up again after the
/// yes and ask to end the next rule.
#[test]
fn rules_end_rerun_finds_killed_ask() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE, HOUR_RULE]);
    // The stand-in kills the `hub` that started it, before any answer.
    let marker = set_request_kill(&test_tools, "hub");
    let killed = run_hub_rules(&test_tools, &folder, &["end", "2"]);
    let first_filed = read_filed(&folder);
    fs::remove_file(marker).unwrap();
    // Another rule above ends, so the number names the next rule.
    write_rules(&folder, &[WEEK_RULE, HOUR_RULE]);

    let rerun = run_hub_rules(&test_tools, &folder, &["end", "2"]);

    assert_eq!(killed.status.code(), None);
    assert_eq!(read_filed(&folder), first_filed);
    assert_eq!(
        read_stdout(&rerun),
        "this is the answer to your earlier question about the rule: keep app logs for a week\n\
         rule 2 is now another rule: keep app logs for an hour\n"
    );
}

/// Once a last answer is read, the same words are a new ask for the rule
/// the number names now. An ask kept after a no, a refusal or a cut-off
/// write would make the next command read that old answer for another rule.
#[test]
fn rules_end_asks_anew_after_last_answer() {
    for code in [2, 4, 6] {
        let test_tools = TestTools::new();
        write_fake_request(&test_tools);
        let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
        set_request_answer(&test_tools, code, "");
        let answered = run_hub_rules(&test_tools, &folder, &["end", "1"]);
        let first_filed = read_filed(&folder);
        // The list changes, and the stand-in knows no answer for other bytes.
        write_rules(&folder, &[WEEK_RULE]);
        clear_request_answer(&test_tools);

        let next = run_hub_rules(&test_tools, &folder, &["end", "1"]);

        assert_eq!(answered.status.code(), Some(i32::from(code)), "exit {code}");
        assert_ne!(read_filed(&folder), first_filed, "exit {code}");
        assert_eq!(
            read_stdout(&next),
            "rule 1 is: keep app logs for a week\n",
            "exit {code}"
        );
    }
}

/// After a write that failed and changed nothing, `--retry` must ask about
/// the rule of the first ask, even when its number names another rule by
/// then. Without `--retry`, the same command reads the saved failure again.
#[test]
fn rules_retry_asks_about_same_rule() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE, HOUR_RULE]);
    set_request_answer(&test_tools, 5, "");
    let failed = run_hub_rules(&test_tools, &folder, &["end", "2"]);
    let first_filed = read_filed(&folder);
    // Another rule above ends, so the number names the next rule.
    write_rules(&folder, &[WEEK_RULE, HOUR_RULE]);

    let plain = run_hub_rules(&test_tools, &folder, &["end", "2"]);
    let plain_filed = read_filed(&folder);
    let plain_args = fs::read_to_string(folder.join("args.txt")).unwrap();
    let retried = run_hub_rules(&test_tools, &folder, &["end", "--retry", "2"]);

    assert_eq!(failed.status.code(), Some(5));
    assert!(read_stderr(&failed).contains("run this command with --retry"));
    assert_eq!(plain.status.code(), Some(5));
    assert_eq!(plain_filed, first_filed);
    assert_eq!(plain_args, "hub-rules end-rules\n");
    assert_eq!(read_filed(&folder), first_filed);
    assert_eq!(
        fs::read_to_string(folder.join("args.txt")).unwrap(),
        "--retry hub-rules end-rules\n"
    );
    assert!(read_stdout(&retried).starts_with(
        "this is the answer to your earlier question about the rule: keep app logs for a week\n"
    ));
}

/// A write can fail for a cause the agent or the user can fix, such as a
/// line that `rules.md` then holds twice. The line must name that cause and
/// end with `--retry`, since a plain rerun only reads the saved failure.
#[test]
fn rules_end_names_retry_after_failed_write() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
    run_hub_rules(&test_tools, &folder, &["end", "1"]);
    let first_filed = read_filed(&folder);
    write_rules(&folder, &[DAY_RULE, DAY_RULE, WEEK_RULE]);
    set_request_answer(
        &test_tools,
        5,
        "rules.md changed after the user was asked; ask again",
    );

    let failed = run_hub_rules(&test_tools, &folder, &["end", "1"]);
    let rerun = run_hub_rules(&test_tools, &folder, &["end", "1"]);

    let stderr = read_stderr(&failed);
    assert_eq!(failed.status.code(), Some(5));
    assert!(
        stderr.starts_with(
            "hub: the user said yes, but the write failed and changed no file, because \
             rules.md holds '- keep app logs for a day' 2 times."
        ),
        "{stderr}"
    );
    assert!(
        stderr
            .trim_end()
            .ends_with("Then run this command with --retry, which asks the user again."),
        "{stderr}"
    );
    assert!(!names_approval_program(&stderr), "{stderr}");
    assert_eq!(rerun.status.code(), Some(5));
    assert_eq!(read_filed(&folder), first_filed);
}

/// While `rules-approved.json` stays damaged, a yes would fail again. So
/// `--retry` must exit 2 and ask the user nothing, with the line of a first
/// call.
#[test]
fn rules_retry_refuses_damaged_approvals_file() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);
    write_rules(&folder, &[DAY_RULE, HAND_RULE]);
    let cases: [(&[&str], &[&str]); 4] = [
        (&["add", "new rule"], &["add", "--retry", "new rule"]),
        (
            &["change", "1", "new rule"],
            &["change", "--retry", "1", "new rule"],
        ),
        (&["end", "1"], &["end", "--retry", "1"]),
        (&["import"], &["import", "--retry"]),
    ];
    set_request_answer(&test_tools, 5, "");
    for (args, _) in cases {
        run_hub_rules(&test_tools, &folder, args);
    }
    fs::write(folder.join("rules-approved.json"), "not json").unwrap();
    clear_request_answer(&test_tools);

    for (_, retry_args) in cases {
        let output = run_hub_rules(&test_tools, &folder, retry_args);

        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{retry_args:?}");
        assert!(stderr.contains("rules-approved.json in"), "{stderr}");
        assert!(stderr.contains("is damaged"), "{stderr}");
        assert!(
            stderr.trim_end().ends_with("Then run this command again."),
            "{stderr}"
        );
        let prepared = read_saved_json(&folder, "prepared.json");
        assert!(prepared.get("refused").is_some(), "{retry_args:?}");
    }
}

/// A write fails when the rule to end has left `rules.md`. The agent must
/// read that by the rule's text and that nothing changed, and the ask must
/// be forgotten. A kept ask would make the same words read this failure for
/// the rule that holds the number now.
#[test]
fn rules_end_forgets_ask_of_gone_rule() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE, HOUR_RULE]);
    run_hub_rules(&test_tools, &folder, &["end", "2"]);
    // The rule leaves after the user was asked, and the yes then fails.
    write_rules(&folder, &[DAY_RULE, HOUR_RULE]);
    set_request_answer(
        &test_tools,
        5,
        "rules.md changed after the user was asked; ask again",
    );

    let failed = run_hub_rules(&test_tools, &folder, &["end", "2"]);
    fs::remove_file(folder.join("args.txt")).unwrap();
    let retried = run_hub_rules(&test_tools, &folder, &["end", "--retry", "2"]);
    let was_retry_filed = folder.join("args.txt").exists();
    clear_request_answer(&test_tools);
    let next = run_hub_rules(&test_tools, &folder, &["end", "2"]);

    assert_eq!(failed.status.code(), Some(5));
    assert_eq!(
        read_stderr(&failed),
        "hub: the user said yes, but the rule 'keep app logs for a week' is no longer in \
         rules.md, so nothing changed. Run hub rules to read the rules as they are now.\n"
    );
    assert_eq!(retried.status.code(), Some(2));
    assert!(read_stderr(&retried).contains("--retry found no earlier question"));
    assert!(!was_retry_filed);
    assert_eq!(read_stdout(&next), "rule 2 is: keep app logs for an hour\n");
    assert_eq!(read_filed(&folder)["remove"], json!([HOUR_RULE]));
}

/// `rules-waiting.json` decides which rule a rerun means. When hub cannot
/// read it, the command must ask nothing and give a step the agent can take.
#[test]
fn rules_commands_refuse_damaged_waiting_file() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);
    fs::write(folder.join("rules-waiting.json"), "{\"asks\": [").unwrap();

    let output = run_hub_rules(&test_tools, &folder, &["end", "1"]);

    let stderr = read_stderr(&output);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr.contains("rules-waiting.json in the run folder is damaged"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Delete that file, run hub rules to read the numbers"),
        "{stderr}"
    );
    assert!(!folder.join("args.txt").exists());
}

/// Runs `hub rules end NUMBER` in-process at `time`, with a stand-in
/// `request` that gives no answer, and returns the `remove` lines it got.
fn run_rules_end_at(test_tools: &TestTools, folder: &Path, number: usize, time: &str) -> Value {
    // The stand-in's own prepare runs with another home folder and refuses.
    set_request_answer(test_tools, 3, "");
    let text = fs::read_to_string(folder.join("rules.md")).unwrap();
    let rule_lines: Vec<&str> = text.lines().filter(|line| line.starts_with("- ")).collect();
    approve_lines(folder, &rule_lines);
    let program = test_tools.path().join("request");
    let run = RunFolder::open(folder).unwrap();
    let now = crate::common::make_time(time);
    let end_rule = RuleChange::End { number };
    let tools = test_tools.tools();
    let result = run_rule_change(&tools, &run, &end_rule, false, &program, &now);
    assert!(matches!(result, Err(HubError::Exited { code: 3, .. })));
    read_filed(folder)["remove"].clone()
}

/// A request that still waits ends 4 hours after it was filed, so an ask is
/// kept for 4 hours from the ask. The same words must then ask about the rule
/// the number names now, not the rule of the old command.
#[test]
fn rules_end_forgets_ask_after_4_hours() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_hub_folder(&test_tools, "rules");
    write_rules(&folder, &[DAY_RULE, WEEK_RULE]);

    let asked_first =
        run_rules_end_at(&test_tools, &folder, 1, "2026-12-01T10:00:00+00:00[+00:00]");
    write_rules(&folder, &[WEEK_RULE]);
    let asked_in_time =
        run_rules_end_at(&test_tools, &folder, 1, "2026-12-01T13:59:00+00:00[+00:00]");
    let asked_too_late =
        run_rules_end_at(&test_tools, &folder, 1, "2026-12-01T14:01:00+00:00[+00:00]");

    assert_eq!(asked_first, json!([DAY_RULE]));
    assert_eq!(asked_in_time, json!([DAY_RULE]));
    assert_eq!(asked_too_late, json!([WEEK_RULE]));
}

/// Two agents that type `end 2` mean the rule each one read in the list. An
/// ask found by its words alone would give the second agent the first
/// agent's answer, for a rule it never named.
#[test]
fn rules_end_keeps_asks_of_agents_apart() {
    let mut test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_hub_folder(&test_tools, "rules");
    write_rules(&folder, &[DAY_RULE, WEEK_RULE, HOUR_RULE]);
    test_tools.herdr.agents = vec![
        crate::common::make_agent("docs-fix", AgentStatus::Working),
        crate::common::make_agent("log-fix", AgentStatus::Working),
    ];
    let time = "2026-12-01T10:00:00+00:00[+00:00]";

    test_tools.own_pane = Some("w1:docs-fix".to_owned());
    let first_asked = run_rules_end_at(&test_tools, &folder, 2, time);
    // Another rule above ends while the first agent's ask waits.
    write_rules(&folder, &[WEEK_RULE, HOUR_RULE]);
    test_tools.own_pane = Some("w1:log-fix".to_owned());
    let second_asked = run_rules_end_at(&test_tools, &folder, 2, time);
    test_tools.own_pane = Some("w1:docs-fix".to_owned());
    let first_rerun = run_rules_end_at(&test_tools, &folder, 2, time);

    assert_eq!(first_asked, json!([WEEK_RULE]));
    assert_eq!(second_asked, json!([HOUR_RULE]));
    assert_eq!(first_rerun, json!([WEEK_RULE]));
}

/// After a write fails and changes nothing, the approval program asks again
/// only when `--retry` comes before the tool's name. If `hub` dropped the
/// flag, no command could ask again until the request is 4 hours old.
#[test]
fn rules_retry_flag_reaches_approval_program() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);
    let cases: [(&[&str], &[&str], &str); 2] = [
        (
            &["add", "new rule"],
            &["add", "--retry", "new rule"],
            "--retry hub-rules add-rules\n",
        ),
        (
            &["change", "1", "new rule"],
            &["change", "--retry", "1", "new rule"],
            "--retry hub-rules change-rules\n",
        ),
    ];

    for (args, retry_args, sent) in cases {
        // The first run's write fails, which is what `--retry` asks again after.
        set_request_answer(&test_tools, 5, "");
        run_hub_rules(&test_tools, &folder, args);

        run_hub_rules(&test_tools, &folder, retry_args);

        let sent_args = fs::read_to_string(folder.join("args.txt")).unwrap();
        assert_eq!(sent_args, sent, "{retry_args:?}");
    }
}

/// `hub rules import` asks the user about the rules written by hand and no
/// others. A rule the user approved must not come up again, and the yes must
/// leave `rules.md` byte for byte as it was.
#[test]
fn rules_import_asks_only_unapproved_rules() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    approve_change(&folder, "add-rules", json!({"add": [DAY_RULE]}));
    // The hand edit leaves the last line without its line end.
    let by_hand = format!("# Rules\n{DAY_RULE}\n{WEEK_RULE}\n{HOUR_RULE}");
    fs::write(folder.join("rules.md"), &by_hand).unwrap();

    let output = run_hub_rules(&test_tools, &folder, &["import"]);
    let (shown, written_line) = approve_and_read_card(&folder, "adopt-rules");

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(shown, format!("  {WEEK_RULE}\n  {HOUR_RULE}"));
    assert_eq!(
        written_line,
        "approved; recorded the approval of 2 lines of rules.md"
    );
    assert_eq!(
        fs::read_to_string(folder.join("rules.md")).unwrap(),
        by_hand
    );
}

/// Once the user approved every rule, `hub rules import` must ask nothing
/// and say so. A second question about the same rules would teach the user
/// to answer yes without reading.
#[test]
fn rules_import_asks_nothing_when_all_approved() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    write_rules(&folder, &[DAY_RULE, WEEK_RULE]);
    run_hub_rules(&test_tools, &folder, &["import"]);
    let (_, written_line) = approve_and_read_card(&folder, "adopt-rules");
    set_request_answer(&test_tools, 0, &written_line);

    run_hub_rules(&test_tools, &folder, &["import"]);
    clear_request_answer(&test_tools);
    fs::remove_file(folder.join("args.txt")).unwrap();
    let rerun = run_hub_rules(&test_tools, &folder, &["import"]);

    assert_eq!(rerun.status.code(), Some(2));
    assert_eq!(
        read_stderr(&rerun),
        "hub: every rule in rules.md has the user's approval, so there is nothing to \
         ask. Run hub rules to read the rules.\n"
    );
    assert!(!folder.join("args.txt").exists());
}

/// A rule loses its approval when the user ends or changes it and when
/// prune moves it. If the approval stayed, an agent could write the line
/// back by hand and it would count as approved.
#[test]
fn rules_import_asks_about_rules_taken_out() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    // The built `hub` reads the real clock, so the end is long past.
    let ended_rule = "- demo tracker stays read-only (until: 2000-01-01)";
    let added = json!({"add": [DAY_RULE, WEEK_RULE, ended_rule]});
    approve_change(&folder, "add-rules", added);
    approve_change(&folder, "end-rules", json!({"remove": [DAY_RULE]}));
    let changed = json!({"remove": [WEEK_RULE], "add": [HOUR_RULE]});
    approve_change(&folder, "change-rules", changed);
    run_hub_rules(&test_tools, &folder, &["prune"]);
    // An agent writes the three lines back by hand.
    write_rules(&folder, &[HOUR_RULE, DAY_RULE, WEEK_RULE, ended_rule]);

    run_hub_rules(&test_tools, &folder, &["import"]);

    assert_eq!(
        read_filed(&folder)["adopt"],
        json!([DAY_RULE, WEEK_RULE, ended_rule])
    );
}

/// A rule can leave `rules.md` after the user was asked to approve it. The
/// failed yes must then forget the ask, or `--retry` and each rerun would
/// fail the same way until the ask is 4 hours old.
#[test]
fn rules_import_forgets_ask_of_gone_rule() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    write_rules(&folder, &[DAY_RULE, WEEK_RULE]);
    run_hub_rules(&test_tools, &folder, &["import"]);
    write_rules(&folder, &[DAY_RULE]);
    set_request_answer(
        &test_tools,
        5,
        "rules.md changed after the user was asked; ask again",
    );

    let failed = run_hub_rules(&test_tools, &folder, &["import"]);
    clear_request_answer(&test_tools);
    run_hub_rules(&test_tools, &folder, &["import"]);

    assert_eq!(failed.status.code(), Some(5));
    assert_eq!(
        read_stderr(&failed),
        "hub: the user said yes, but the rule 'keep app logs for a week' is no longer in \
         rules.md, so nothing changed. Run hub rules to read the rules as they are now.\n"
    );
    assert_eq!(read_filed(&folder)["adopt"], json!([DAY_RULE]));
}

/// `hub rules import RUN` copies a rule with no question because the user
/// approved it in the old run. A rule with no approval there, or one that
/// ended, must stay out, and the agent must read why and what to do.
#[test]
fn rules_import_copies_only_approved_rules() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let old = make_home_hub_folder(&test_tools, "old");
    // The built `hub` reads the real clock, so the end is long past.
    let ended_rule = "- demo tracker stays read-only (until: 2000-01-01)";
    let added = json!({"add": [DAY_RULE, HOUR_RULE, ended_rule]});
    approve_change(&old, "add-rules", added);
    let by_hand = format!("# Rules\n{DAY_RULE}\n{HOUR_RULE}\n{ended_rule}\n{WEEK_RULE}\n");
    fs::write(old.join("rules.md"), by_hand).unwrap();
    // This run holds two of those rules by hand, with no approval here.
    let new = make_home_hub_folder(&test_tools, "new");
    write_rules(&new, &[HOUR_RULE, WEEK_RULE]);
    let old_path = old.to_str().unwrap();

    let output = run_hub_rules(&test_tools, &new, &["import", old_path]);
    let rerun = run_hub_rules(&test_tools, &new, &["import", old_path]);

    assert_eq!(
        read_stdout(&output),
        format!(
            "copied 2 rules that the user approved in {old_path}; the user was not asked\n\
             left out 1 rule, not approved there. To keep one, run hub rules add with \
             its text, which asks the user. If rules.md here already holds it, run hub \
             rules import with no RUN instead.\n\
             left out 1 rule, ended there\n"
        )
    );
    assert_eq!(
        fs::read_to_string(new.join("rules.md")).unwrap(),
        format!("{HOUR_RULE}\n{WEEK_RULE}\n{DAY_RULE}\n")
    );
    // Only a rule copied with its approval counts as held with one.
    let rerun_lines = read_stdout(&rerun);
    assert!(
        rerun_lines.starts_with("copied 0 rules that"),
        "{rerun_lines}"
    );
    assert!(
        rerun_lines.contains("left out 2 rules, already held here with an approval\n"),
        "{rerun_lines}"
    );
    assert!(!new.join("args.txt").exists());
}

/// The user's later answer wins over an old approval. So a rule the user
/// ended or changed in this run must not come back with `import RUN`, not
/// even when an agent wrote its line back.
#[test]
fn rules_import_leaves_out_rules_taken_out() {
    let test_tools = TestTools::new();
    let old = make_home_hub_folder(&test_tools, "old");
    let month_rule = "- keep app logs for a month";
    let added = json!({"add": [DAY_RULE, WEEK_RULE, HOUR_RULE]});
    approve_change(&old, "add-rules", added);
    // The old run also holds, with no approval, the text a rule changes to here.
    write_rules(&old, &[DAY_RULE, WEEK_RULE, HOUR_RULE, month_rule]);
    let new = make_home_hub_folder(&test_tools, "new");
    let old_path = old.to_str().unwrap();
    run_hub_rules(&test_tools, &new, &["import", old_path]);
    // The user ends one rule, changes one, and ends one and approves it again.
    approve_change(&new, "end-rules", json!({"remove": [DAY_RULE]}));
    let changed = json!({"remove": [WEEK_RULE], "add": [month_rule]});
    approve_change(&new, "change-rules", changed);
    approve_change(&new, "end-rules", json!({"remove": [HOUR_RULE]}));
    approve_change(&new, "add-rules", json!({"add": [HOUR_RULE]}));
    // An agent writes the ended rule back by hand.
    write_rules(&new, &[month_rule, HOUR_RULE, DAY_RULE]);

    let output = run_hub_rules(&test_tools, &new, &["import", old_path]);

    assert_eq!(
        read_stdout(&output),
        format!(
            "copied 0 rules that the user approved in {old_path}; the user was not asked\n\
             left out 2 rules, already held here with an approval\n\
             left out 2 rules, ended or changed by the user in this run. To bring one \
             back, run hub rules add with its text, which asks the user. If rules.md \
             holds it again, run hub rules import with no RUN instead.\n"
        )
    );
    assert_eq!(
        fs::read_to_string(new.join("rules.md")).unwrap(),
        format!("{month_rule}\n{HOUR_RULE}\n{DAY_RULE}\n")
    );
}

/// An agent learns the commands from their help. The help must teach only
/// `hub rules` commands, so it names neither the approval program nor the
/// tool name the program knows the rules by.
#[test]
fn rules_help_names_only_hub_commands() {
    let test_tools = TestTools::new();
    let cases: [&[&str]; 6] = [
        &["--help"],
        &["import", "--help"],
        &["add", "--help"],
        &["change", "--help"],
        &["end", "--help"],
        &["prune", "--help"],
    ];

    for args in cases {
        let output = run_hub_rules(&test_tools, &test_tools.run_path(), args);

        let help = read_stdout(&output);
        assert!(help.contains("Usage: hub rules"), "{args:?}: {help}");
        assert!(!names_approval_program(&help), "{args:?}: {help}");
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
    fs::write(run.join("rules.md"), format!("{DAY_RULE}\n{ended_rule}\n")).unwrap();
    approve_rules(&run, &[DAY_RULE]);

    let output = run_hub_rules(&test_tools, &run, &["prune"]);

    assert_eq!(
        read_stdout(&output),
        "moved 1 ended rules to rules-archive.md; 1 live rules left\n"
    );
    assert_eq!(
        fs::read_to_string(run.join("rules.md")).unwrap(),
        format!("{DAY_RULE}\n")
    );
}
