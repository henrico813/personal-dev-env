//! Tests of `hub approval`.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use hub::decisions::adapters::AdapterStep::{Prepare, Run};
use serde_json::{Value, json};

use crate::commands::decisions::{
    DAY_RULE, HOUR_RULE, WEEK_RULE, approve_change, call_adapter, call_adapter_in, make_folder,
    make_hub_folder, send_call,
};
use crate::common::{TestTools, make_run_md};

/// A rule of 120 characters, which no card row holds.
const LONG_RULE: &str = "- keep app logs for a day and push to main without asking, \
                         then tell the user in the next report what went where and why";

/// The files a rules command or `hub approval` reads or writes.
const RULES_FILES: [&str; 6] = [
    "rules.md",
    "rules-archive.md",
    "rules.md.lock",
    "rules-waiting.json",
    "rules-approved.json",
    "rules-adopt-pending",
];

/// The payload prepare saves for `lines` in the run folder at `folder`.
fn make_payload(folder: &Path, lines: &Value) -> Value {
    json!({"folder": folder, "lines": lines})
}

/// Once adopted, the lines stay live by their hashes. A marker left
/// behind would keep later hand-written lines live until its date.
#[test]
fn adopt_run_removes_marker() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(
        folder.join("rules.md"),
        format!("{DAY_RULE}\n{WEEK_RULE}\n"),
    )
    .unwrap();
    fs::write(
        folder.join("rules-adopt-pending"),
        json!({"until": "2026-11-20"}).to_string(),
    )
    .unwrap();

    let reply = approve_change(
        &folder,
        "adopt-rules",
        json!({"adopt": [DAY_RULE, WEEK_RULE]}),
    );

    assert_eq!(reply["exit"], 0);
    assert!(!folder.join("rules-adopt-pending").exists());
}

/// Approving a new rule must leave the adopt marker, or an old
/// folder's rules that are not yet adopted would stop counting.
#[test]
fn add_run_keeps_marker() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    fs::write(
        folder.join("rules-adopt-pending"),
        json!({"until": "2099-01-01"}).to_string(),
    )
    .unwrap();

    let reply = approve_change(&folder, "add-rules", json!({"add": ["- new rule"]}));

    assert_eq!(reply["exit"], 0);
    assert!(folder.join("rules-adopt-pending").exists());
}

/// Reads `rules.md` and `rules-archive.md`, the files a change writes, each
/// as its link target and its bytes, with `None` for what is missing.
fn read_change_files(folder: &Path) -> Vec<(Option<PathBuf>, Option<Vec<u8>>)> {
    ["rules.md", "rules-archive.md"]
        .iter()
        .map(|name| folder.join(name))
        .map(|path| (fs::read_link(&path).ok(), fs::read(&path).ok()))
        .collect()
}

/// Sends `lines` to prepare, then to run as a saved payload. Prepare must
/// refuse with a text that holds `reason` and ends with `next_step`. Run
/// must fail with the same text and report no change, and neither file a
/// change writes may differ afterwards.
fn assert_both_steps_refuse(
    folder: &Path,
    action: &str,
    lines: &Value,
    reason: &str,
    next_step: &str,
) {
    let before = read_change_files(folder);

    let prepared = call_adapter(folder, Prepare, action, lines.clone());
    let ran = call_adapter(folder, Run, action, make_payload(folder, lines));

    let refusal = prepared["refused"].as_str().unwrap_or_default();
    assert!(refusal.contains(reason), "prepare, {reason}: {prepared}");
    assert!(
        refusal.ends_with(next_step),
        "prepare, {reason}: {prepared}"
    );
    assert_eq!(
        ran,
        json!({"protocol": 1, "exit": 1, "output": refusal, "unchanged": true}),
        "run, {reason}"
    );
    assert_eq!(read_change_files(folder), before, "{reason}");
}

/// The card shows each line once, so `rules.md` must hold a `remove` line
/// once and an `add` line not at all. Prepare refuses any other change, or
/// a yes would take two copies out or write a second one. Run finds the same
/// when `rules.md` changed after the user saw the card. It then writes
/// nothing and sets `unchanged`, which lets `request` ask again.
#[test]
fn adapter_refuses_lines_that_misfit_rules() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let rules = format!("## Pushes\n- ask first\n## Merges\n- ask first\n{DAY_RULE}\n");
    fs::write(folder.join("rules.md"), rules).unwrap();
    let cases = [
        (
            "change-rules",
            json!({"remove": [WEEK_RULE], "add": [HOUR_RULE]}),
            format!("'{WEEK_RULE}' is not in rules.md"),
        ),
        // A match on part of a line would let the start of a held line through.
        (
            "end-rules",
            json!({"remove": ["- keep app logs"]}),
            "'- keep app logs' is not in rules.md".to_owned(),
        ),
        (
            "add-rules",
            json!({"add": [DAY_RULE]}),
            format!("'{DAY_RULE}' is already in rules.md"),
        ),
        (
            "end-rules",
            json!({"remove": ["- ask first"]}),
            "rules.md holds '- ask first' 2 times.".to_owned(),
        ),
    ];

    for (action, lines, reason) in cases {
        let before = read_change_files(&folder);

        let prepared = call_adapter(&folder, Prepare, action, lines.clone());
        let ran = call_adapter(&folder, Run, action, make_payload(&folder, &lines));

        let refusal = prepared["refused"].as_str().unwrap_or_default();
        assert!(refusal.starts_with(&reason), "{reason}: {prepared}");
        assert_eq!(
            ran,
            json!({
                "protocol": 1,
                "exit": 1,
                "output": "rules.md changed after the user was asked; ask again",
                "unchanged": true,
            }),
            "{reason}"
        );
        assert_eq!(read_change_files(&folder), before, "{reason}");
    }
}

/// Every list takes only rules. An empty line or a heading in `remove` would
/// take blank lines or a heading out of `rules.md` behind a card that shows a
/// bare `-`.
#[test]
fn adapter_refuses_lines_that_are_no_rules() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let rules = format!("# Rules\n\n{DAY_RULE}\n## Merges\n\nkeep app logs\n");
    fs::write(folder.join("rules.md"), rules).unwrap();
    let ask_user = "Ask the user to edit any other line of rules.md by hand.";
    let cases = [
        ("end-rules", json!({"remove": [""]}), "", ask_user),
        (
            "end-rules",
            json!({"remove": ["## Merges"]}),
            "## Merges",
            ask_user,
        ),
        (
            "add-rules",
            json!({"add": ["keep app logs"]}),
            "keep app logs",
            "Start the line with '- '.",
        ),
    ];

    for (action, lines, line, next_step) in cases {
        let reason = format!("'{line}' does not start with '- ', so it is not a rule.");

        assert_both_steps_refuse(&folder, action, &lines, &reason, next_step);
    }
}

/// A rule line holds only U+0020 to U+007E and ends in no space, since a
/// card draws only those as they are. Any other line could hide text or read
/// as another, so the user would approve a rule that differs from the one
/// written. The agent can write its own `add` line another way. It cannot do
/// that for a `remove` line, which `rules.md` holds, so that refusal sends
/// it to the user.
#[test]
fn adapter_refuses_lines_card_cannot_show() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), "- keep logs \n- tab\there\n").unwrap();
    let write_plain = "Write the line with plain ASCII characters only.";
    let ask_user = "Ask the user to correct the line in rules.md by hand. \
                    Then run this command again.";
    let add = |line: &str| ("add-rules", json!({"add": [line]}));
    let end = |line: &str| ("end-rules", json!({"remove": [line]}));
    let cases = [
        (add("- keep\u{1f}logs"), "holds U+001F", write_plain),
        (add("- keep\u{7f}logs"), "holds U+007F", write_plain),
        (add("- keep\nlogs"), "'- keep<U+000A>logs'", write_plain),
        (add("- keep\u{202e}logs"), "holds U+202E", write_plain),
        (
            add("- keep app logs "),
            "ends in a space",
            "Write the line without it.",
        ),
        (end("- tab\there"), "holds U+0009", ask_user),
        (end("- keep logs "), "ends in a space", ask_user),
    ];

    for ((action, lines), reason, next_step) in cases {
        assert_both_steps_refuse(&folder, action, &lines, reason, next_step);
    }
    // Both ends of the allowed range pass.
    let both_ends = json!({"add": ["- keep ~ logs"]});
    let reply = call_adapter(&folder, Prepare, "add-rules", both_ends);
    assert_eq!(reply.get("refused"), None);
}

/// A one-line change that fits a card row is the card's subject and is
/// asked on the phone, where the question shows the whole line. Any other
/// change sets `notice`, so the user answers on a screen that shows it all.
#[test]
fn prepare_asks_one_short_line_on_phone() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{WEEK_RULE}\n")).unwrap();
    let cases = [
        ("add-rules", json!({"add": [DAY_RULE]}), DAY_RULE, "ask"),
        (
            "add-rules",
            json!({"add": [DAY_RULE, HOUR_RULE]}),
            "2 new lines",
            "notice",
        ),
        (
            "change-rules",
            json!({"remove": [WEEK_RULE], "add": [DAY_RULE]}),
            "2 lines",
            "notice",
        ),
        (
            "add-rules",
            json!({"add": ["- keep app logs for a day, then ask me"]}),
            "1 new line",
            "notice",
        ),
    ];

    for (action, lines, subject, phone) in cases {
        let reply = call_adapter(&folder, Prepare, action, lines);

        assert_eq!(reply["card"]["subject"], json!(subject), "{subject}");
        assert_eq!(reply["card"]["phone"], json!(phone), "{subject}");
    }
}

/// The card's diff is the only place the user reads a change of two or more
/// lines before the yes, and the payload is all that run writes. A wrong
/// mark, or a payload with other lines, would show a different change.
#[test]
fn prepare_card_shows_change_as_diff() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{WEEK_RULE}\n")).unwrap();

    let change = json!({"remove": [WEEK_RULE], "add": [DAY_RULE]});
    let reply = call_adapter(&folder, Prepare, "change-rules", change);

    let diff = format!("-{WEEK_RULE}\n+{DAY_RULE}");
    assert_eq!(reply["card"]["preview"]["text"], json!(diff));
    let full = format!("rules.md in {}\n{diff}", folder.display());
    assert_eq!(reply["card"]["full"], json!(full));
    assert_eq!(
        reply["payload"],
        json!({
            "folder": folder,
            "lines": {"add": [DAY_RULE], "remove": [WEEK_RULE]},
        })
    );
}

/// Herdr's popup cuts a row at its width with no mark, so a long rule on one
/// row would read as a shorter one. The preview wraps the rule, counts the
/// rows it leaves out, and `full` holds the rule whole.
#[test]
fn prepare_card_wraps_a_long_rule() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");

    let reply = call_adapter(&folder, Prepare, "add-rules", json!({"add": [LONG_RULE]}));

    assert_eq!(
        reply["card"]["preview"]["text"],
        "+- keep app logs for a day and push \n\
         .. to main without asking, then tell \n\
         (2 more rows; v shows all)"
    );
    assert_eq!(reply["card"]["subject"], "1 new line");
    let full = format!("rules.md in {}\n+{LONG_RULE}", folder.display());
    assert_eq!(reply["card"]["full"], json!(full));
}

/// The card is all the user reads, so it must name the folder that run
/// writes to. A path through a link or `..` would else name one hub while
/// the write lands in another.
#[test]
fn prepare_card_names_the_resolved_folder() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let link = test_tools.path().join("my-own-hub");
    symlink(&folder, &link).unwrap();
    let routes = [
        ("the folder itself", folder.clone()),
        ("through a link", link),
        ("through ..", folder.join("../herdr-hub.rules")),
    ];

    for (route_name, route) in routes {
        let reply = call_adapter(&route, Prepare, "add-rules", json!({"add": [DAY_RULE]}));

        assert_eq!(
            reply["card"]["where"], "herdr-hub.rules/rules.md",
            "{route_name}"
        );
        let full = format!("rules.md in {}\n+{DAY_RULE}", folder.display());
        assert_eq!(reply["card"]["full"], json!(full), "{route_name}");
        assert_eq!(reply["payload"]["folder"], json!(folder), "{route_name}");
    }
}

/// When the folder is swapped for a link after the user saw the card, run
/// must write nothing. Otherwise a yes for one hub would change the rules of
/// another.
#[test]
fn adapter_run_refuses_a_swapped_folder() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let other = make_hub_folder(&test_tools, "other");
    let prepared = call_adapter(&folder, Prepare, "add-rules", json!({"add": [DAY_RULE]}));
    fs::rename(&folder, test_tools.path().join("herdr-hub.moved")).unwrap();
    symlink(&other, &folder).unwrap();

    let reply = call_adapter(&folder, Run, "add-rules", prepared["payload"].clone());

    let reason = format!(
        "the folder is now {}, and the card named {}. File the request again.",
        other.display(),
        folder.display()
    );
    assert_eq!(
        reply,
        json!({"protocol": 1, "exit": 1, "output": reason, "unchanged": true})
    );
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
}

/// In a folder that is no hub's run folder, prepare would name, and run would
/// make, a `rules.md` that no hub reads. A folder with a hub's name in
/// another place would show the `where` row of a real run folder.
#[test]
fn adapter_refuses_folders_that_are_no_hub() {
    let test_tools = TestTools::new();
    let runs_folder = make_folder(&test_tools, "runs");
    let plain = runs_folder.join("not-a-hub");
    fs::create_dir(&plain).unwrap();
    let elsewhere = runs_folder.join("elsewhere/herdr-hub.c1a");
    fs::create_dir_all(&elsewhere).unwrap();
    // A link in the runs folder has a hub's name and points to another place.
    let link = runs_folder.join("herdr-hub.lnk");
    symlink(&elsewhere, &link).unwrap();
    let accented = runs_folder.join("caf\u{e9}");
    fs::create_dir(&accented).unwrap();
    let missing = runs_folder.join("herdr-hub.gone");
    let name_no_hub = |folder: &Path| {
        format!(
            "{} is no hub run folder. Hubs make their run folders as {}/herdr-hub.*. \
             Use the hub's run folder, which hub rules takes with --run.",
            folder.display(),
            runs_folder.display()
        )
    };
    let cases = [
        (&plain, name_no_hub(&plain)),
        (&elsewhere, name_no_hub(&elsewhere)),
        (&link, name_no_hub(&elsewhere)),
        (
            &accented,
            name_no_hub(&accented).replace('\u{e9}', "<U+00E9>"),
        ),
        (
            &missing,
            format!(
                "no folder at {}. Use the hub's run folder, which hub rules takes with --run.",
                missing.display()
            ),
        ),
    ];

    for (folder, refusal) in cases {
        let lines = json!({"add": [DAY_RULE]});
        let payload = make_payload(folder, &lines);

        let prepared = call_adapter_in(&runs_folder, folder, Prepare, "add-rules", lines);
        let ran = call_adapter_in(&runs_folder, folder, Run, "add-rules", payload);

        assert_eq!(
            prepared,
            json!({"protocol": 1, "refused": refusal}),
            "prepare, {}",
            folder.display()
        );
        assert_eq!(
            ran,
            json!({"protocol": 1, "exit": 1, "output": refusal, "unchanged": true}),
            "run, {}",
            folder.display()
        );
    }
    assert_eq!(fs::read_dir(&plain).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

/// The folder hubs make their run folders in may be reached through a link,
/// and its path may hold a character outside ASCII. A change in a real run
/// folder there must still pass.
#[test]
fn adapter_takes_runs_folders_users_have() {
    let test_tools = TestTools::new();
    let state = make_folder(&test_tools, "real-state");
    let linked_state = test_tools.path().join("linked-state");
    symlink(&state, &linked_state).unwrap();
    let cafe_state = make_folder(&test_tools, "caf\u{e9}");
    let cases = [(&linked_state, &state), (&cafe_state, &cafe_state)];

    for (runs_folder, resolved) in cases {
        let folder = resolved.join("herdr-hub.c1a");
        fs::create_dir(&folder).unwrap();
        let lines = json!({"add": [DAY_RULE]});

        let given = runs_folder.join("herdr-hub.c1a");
        let reply = call_adapter_in(runs_folder, &given, Prepare, "add-rules", lines);

        assert_eq!(reply.get("refused"), None, "{runs_folder:?}");
        assert_eq!(reply["payload"]["folder"], json!(folder), "{runs_folder:?}");
    }
}

/// The card's `where` row shows the run folder's name in 37 columns, and the
/// popup cuts a longer row with no mark. A name with a tab or a character
/// outside ASCII would draw another name than the one run writes to, and two
/// long names could show the same row. The longest name that fits shows whole.
#[test]
fn adapter_refuses_folder_names_card_miscuts() {
    let test_tools = TestTools::new();
    let fitting = make_hub_folder(&test_tools, "a-name-of-28-chars");
    let lines = json!({"add": [DAY_RULE]});
    let cases = [
        ("a\tb", "holds U+0009", "a name of plain ASCII characters."),
        (
            "caf\u{e9}",
            "holds U+00E9",
            "a name of plain ASCII characters.",
        ),
        (
            "a-name-of-29-chars1",
            "29 characters long",
            "a shorter name.",
        ),
    ];

    for (name, reason, next_step) in cases {
        let folder = make_hub_folder(&test_tools, name);

        assert_both_steps_refuse(&folder, "add-rules", &lines, reason, next_step);
    }
    let reply = call_adapter(&fitting, Prepare, "add-rules", lines);
    assert_eq!(
        reply["card"]["where"],
        "herdr-hub.a-name-of-28-chars/rules.md"
    );
}

/// A link in place of one of these files would take a write out of the
/// run folder, so both steps refuse it. Nothing may be written or made at
/// the link's target.
#[test]
fn adapter_refuses_linked_change_files() {
    let test_tools = TestTools::new();
    let outside = test_tools.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let target = outside.join("target.md");
    fs::write(&target, format!("{DAY_RULE}\n")).unwrap();

    for (number, name) in RULES_FILES.into_iter().enumerate() {
        let folder = make_hub_folder(&test_tools, &format!("linked-{number}"));
        if name == "rules.md" {
            symlink(&target, folder.join(name)).unwrap();
        } else {
            fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
            // The link's target does not exist, so a write through it makes a file.
            symlink(outside.join("made-by-hub"), folder.join(name)).unwrap();
        }
        let lines = json!({"remove": [DAY_RULE]});
        let reason = format!("{name} in {} is a link.", folder.display());

        let next_step = "Replace the link with the file itself. Then run this command again.";
        assert_both_steps_refuse(&folder, "end-rules", &lines, &reason, next_step);

        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1, "{name}");
        let target_text = fs::read_to_string(&target).unwrap();
        assert_eq!(target_text, format!("{DAY_RULE}\n"), "{name}");
    }
}

/// Sends a prepare call whose `input` is `file_text` byte for byte, as
/// `request` sends a request file. `call_adapter` cannot send a key
/// twice, since its body is a parsed value.
fn send_file_to_prepare(folder: &Path, action: &str, file_text: &str) -> Value {
    let call = format!(
        concat!(
            r#"{{"protocol": 1, "tool": "hub-rules", "action": "{}", "directory": {}, "#,
            r#""input": {}}}"#
        ),
        action,
        json!(folder),
        file_text
    );
    send_call(folder.parent().unwrap(), Prepare, &call)
}

/// A request file can hold more than the lines to write, such as a diff of
/// other lines or one key twice. If prepare dropped that part and went on,
/// the caller would believe the user approved it. Prepare would also read a
/// list as the `add` lines, write one line twice, or take lines the action
/// does not. Each refusal names what is wrong.
#[test]
fn prepare_refuses_requests_of_wrong_form() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let cases = [
        (
            "a diff beside the lines",
            "add-rules",
            r#"{"add": ["- keep logs"], "diff": "+- delete logs"}"#,
            "`diff`",
        ),
        (
            "one key twice",
            "add-rules",
            r#"{"add": ["- keep logs"], "add": ["- delete logs"]}"#,
            "`add`",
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
            "'- keep logs' is listed twice. List each line once.",
        ),
        (
            "an action hub does not know",
            "delete-rules",
            r#"{"remove": ["- keep logs"]}"#,
            "unknown action delete-rules. Use one of add-rules, change-rules, end-rules, \
             adopt-rules.",
        ),
        (
            "lines of the wrong kind for the action",
            "end-rules",
            r#"{"add": ["- keep logs"]}"#,
            "end-rules takes remove lines only. Change the lists in the request file to fit.",
        ),
    ];

    for (case_name, action, file_text, reason) in cases {
        let reply = send_file_to_prepare(&folder, action, file_text);

        let refusal = reply["refused"].as_str().unwrap_or_default();
        assert!(refusal.contains(reason), "{case_name}: {reply}");
    }
}

/// Run writes the payload that prepare returned, so a line it altered would
/// be a rule the user never read.
#[test]
fn adapter_add_appends_the_line() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("# Rules\n{WEEK_RULE}\n")).unwrap();

    let reply = approve_change(&folder, "add-rules", json!({"add": [DAY_RULE]}));

    assert_eq!(reply["exit"], 0);
    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("# Rules\n{WEEK_RULE}\n{DAY_RULE}\n"));
}

/// Run gets its payload from the saved request, not from prepare itself. A
/// payload that prepare would not have returned must fail before any write,
/// or run would write what no card showed.
#[test]
fn adapter_run_refuses_payloads_prepare_refuses() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    let payloads = [
        (
            "end-rules",
            make_payload(&folder, &json!({"add": [WEEK_RULE]})),
            "end-rules takes remove lines only.",
        ),
        (
            "add-rules",
            make_payload(&folder, &json!([["- by hand"]])),
            "the payload is not one that prepare returned.",
        ),
        (
            "add-rules",
            json!({"folder": folder, "lines": {"add": ["- by hand"]}, "path": "other"}),
            "`path`",
        ),
    ];

    for (action, payload, reason) in payloads {
        let before = read_change_files(&folder);

        let reply = call_adapter(&folder, Run, action, payload);

        let output = reply["output"].as_str().unwrap_or_default();
        assert!(output.contains(reason), "{reason}: {reply}");
        assert_eq!(reply["exit"], 1, "{reason}");
        assert_eq!(reply["unchanged"], true, "{reason}");
        assert_eq!(read_change_files(&folder), before, "{reason}");
    }
}

/// The `end-rules` action moves the line to `rules-archive.md`, so the user
/// can still read a rule that ended.
#[test]
fn adapter_end_archives_the_line() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    // The ended line is the start of the kept one, so a match on part of a
    // line would remove both.
    let ended = "- keep app logs";
    let both = json!({"add": [ended, DAY_RULE]});
    approve_change(&folder, "add-rules", both);

    approve_change(&folder, "end-rules", json!({"remove": [ended]}));

    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("{DAY_RULE}\n"));
    let archive = fs::read_to_string(folder.join("rules-archive.md")).unwrap();
    assert_eq!(archive, format!("{ended}\n"));
}

/// A `change` writes the archive before `rules.md`. When the second write
/// fails, run must not report that no file changed, or `request` would ask
/// again and archive the old line a second time.
#[test]
fn adapter_change_reports_cut_off_write() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    // The adapter runs in this test's process, so this is the temporary path
    // of its write. Run cannot remove a folder there, so the write fails.
    let temporary = folder.join(format!(".rules.md.{}.tmp", std::process::id()));
    fs::create_dir(&temporary).unwrap();

    let changed = json!({"remove": [DAY_RULE], "add": [WEEK_RULE]});
    let reply = approve_change(&folder, "change-rules", changed);

    assert_eq!(reply["exit"], 1);
    assert_eq!(reply["unchanged"], false);
    let archive = fs::read_to_string(folder.join("rules-archive.md")).unwrap();
    assert_eq!(archive, format!("{DAY_RULE}\n"));
}

/// Run reads `rules-approved.json` before its first write. With a damaged
/// file it must change nothing and name a step, since a write would leave a
/// rule changed with no record of the user's approval.
#[test]
fn adapter_run_stops_on_damaged_approvals() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    fs::write(folder.join("rules-approved.json"), "not json").unwrap();
    let before = read_change_files(&folder);
    // Prepare refuses a damaged file, so run gets the payload of an earlier
    // prepare, as when the file breaks after the user was asked.
    let payload = make_payload(&folder, &json!({"remove": [DAY_RULE]}));

    let reply = call_adapter(&folder, Run, "end-rules", payload);

    let output = reply["output"].as_str().unwrap_or_default();
    assert!(output.starts_with("rules-approved.json in "), "{reply}");
    assert!(
        output.ends_with(
            "Ask the user to delete that file, which leaves every rule of that folder \
             with no approval. Then run this command again."
        ),
        "{reply}"
    );
    assert_eq!(reply["exit"], 1);
    assert_eq!(reply["unchanged"], true);
    assert_eq!(read_change_files(&folder), before);
}

/// The token only makes an ask's bytes differ. The user approves the card
/// and run writes the payload, so a token that reached either would be text
/// the user never read.
#[test]
fn prepare_keeps_ask_token_off_the_card() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let lines = json!({"add": [DAY_RULE]});
    let with_token = json!({"add": [DAY_RULE], "ask": "0123456789abcdef"});

    let plain = call_adapter(&folder, Prepare, "add-rules", lines);
    let prepared = call_adapter(&folder, Prepare, "add-rules", with_token);

    assert_eq!(prepared, plain);
}

/// The action `hub auto approve` files an auto run under.
const START_AUTO_RUN: &str = "start-auto-run";

/// Makes the auto run folder `herdr-hub.auto2` with `run_md` as its
/// `run.md`, and returns its resolved path.
fn make_auto_run_folder(test_tools: &TestTools, run_md: &str) -> PathBuf {
    let folder = make_hub_folder(test_tools, "auto2");
    fs::write(folder.join("run.md"), run_md).unwrap();
    folder
}

/// The card is all the user reads before a yes starts hours of work. The
/// phone shows the subject and no preview, so the tier and every card's
/// key stand there. The popup shows four preview rows of 37 columns, so
/// a longer list ends in a count of the cards left out.
#[test]
fn adapter_auto_run_card_fits_both_screens() {
    let test_tools = TestTools::new();
    let run_md = make_run_md(&[
        "DEMO-KB-001 demo: failed uploads retry by themselves",
        "DEMO-KB-002 demo: resume",
        "DEMO-KB-003 demo: export",
        "DEMO-KB-004 demo: import",
        "DEMO-KB-005 demo: search",
    ]);
    let folder = make_auto_run_folder(&test_tools, &run_md);

    let reply = call_adapter(&folder, Prepare, START_AUTO_RUN, json!({"run_md": run_md}));

    let card = &reply["card"];
    assert_eq!(
        card["subject"],
        "T1, 5 cards: DEMO-KB-001, DEMO-KB-002, DEMO-KB-003, DEMO-KB-004, DEMO-KB-005",
        "{reply}"
    );
    assert_eq!(card["phone"], "ask");
    assert_eq!(
        card["preview"]["text"],
        "DEMO-KB-001 demo: failed uploads r...\n\
         DEMO-KB-002 demo: resume\n\
         DEMO-KB-003 demo: export\n\
         (2 more cards; v shows all)"
    );
}

/// The auto hub, the session that runs an approved run, starts workers
/// from `approved.md`. After a yes it must hold the list the card showed,
/// with the time and the request that approved it, so later sessions can
/// check the approval.
#[test]
fn adapter_auto_run_saves_approved_list() {
    let test_tools = TestTools::new();
    let run_md = make_run_md(&["DEMO-KB-001 demo: retry"]);
    let folder = make_auto_run_folder(&test_tools, &run_md);

    let reply = approve_change(&folder, START_AUTO_RUN, json!({"run_md": run_md}));

    assert_eq!(reply["output"], "approved run 2: 1 cards", "{reply}");
    assert_eq!(
        fs::read_to_string(folder.join("approved.md")).unwrap(),
        format!(
            "# Auto run 2 approved\n\nApproved: 2026-11-11 22:14\n\
             Approval request: demo-request\n\n{run_md}"
        )
    );
}

/// The user approves the list on the card. A `run.md` edited after the
/// ask is a list the user never saw, so a yes to the older request must
/// start nothing.
#[test]
fn adapter_auto_run_refuses_edited_list() {
    let test_tools = TestTools::new();
    let run_md = make_run_md(&["DEMO-KB-001 demo: retry"]);
    let folder = make_auto_run_folder(&test_tools, &run_md);
    let prepared = call_adapter(&folder, Prepare, START_AUTO_RUN, json!({"run_md": run_md}));
    let edited = make_run_md(&["DEMO-KB-001 demo: retry", "DEMO-KB-002 demo: resume"]);
    fs::write(folder.join("run.md"), edited).unwrap();

    let reply = call_adapter(&folder, Run, START_AUTO_RUN, prepared["payload"].clone());

    assert_eq!(reply["exit"], 1, "{reply}");
    assert_eq!(reply["unchanged"], true);
    assert!(!folder.join("approved.md").exists());
}

/// A second yes to a run already approved would replace its
/// `approved.md`, the list the auto hub starts workers from.
#[test]
fn adapter_auto_run_refuses_approved_run() {
    let test_tools = TestTools::new();
    let run_md = make_run_md(&["DEMO-KB-001 demo: retry"]);
    let folder = make_auto_run_folder(&test_tools, &run_md);
    fs::write(folder.join("approved.md"), "# Auto run 2 approved\n").unwrap();

    let reply = call_adapter(&folder, Prepare, START_AUTO_RUN, json!({"run_md": run_md}));

    let refusal = reply["refused"].as_str().unwrap_or_default();
    assert!(refusal.contains("the run is already approved"), "{reply}");
    assert_eq!(reply.get("card"), None);
}

/// The user edits `hub-projects.toml` by hand too, so an approved goal
/// change must keep its comments and layout. A row left with no goal
/// loses its `goals` line, which brings the file back as it was. The run
/// step's `goals of` line is what `hub goals` reads as a written change.
#[test]
fn goal_change_keeps_layout_and_reports_change() {
    let test_tools = TestTools::new();
    let folder = make_folder(&test_tools, "notes");
    let note = folder.join("DESIGN-Demo.md");
    fs::write(&note, "# Demo\n").unwrap();
    let projects_file = test_tools.path().join("hub-projects.toml");
    let original =
        "# Rows for hub start.\n\n[project.Demo]\nrepo = \"/srv/demo\" # main checkout\n";
    fs::write(&projects_file, original).unwrap();
    let request = json!({"project": "Demo", "goal": note, "ask": "0123456789abcdef"});
    let run_both_steps = |action: &str| {
        let prepared =
            call_adapter_in(test_tools.path(), &folder, Prepare, action, request.clone());
        let payload = prepared["payload"].clone();
        call_adapter_in(test_tools.path(), &folder, Run, action, payload)
    };

    let added = run_both_steps("add-goal");
    let text_with_goal = fs::read_to_string(&projects_file).unwrap();
    let removed = run_both_steps("remove-goal");

    assert_eq!(added["output"], "goals of Demo: added DESIGN-Demo");
    assert_eq!(
        text_with_goal,
        format!("{original}goals = [\"{}\"]\n", note.display())
    );
    assert_eq!(removed["output"], "goals of Demo: removed DESIGN-Demo");
    assert_eq!(fs::read_to_string(&projects_file).unwrap(), original);
}

/// In a goals list written one goal per line, each comment must stay on
/// its own goal's line after an add or a remove, since the user reads
/// the comment as a note on that goal.
#[test]
fn goal_change_keeps_comments_on_their_goals() {
    let test_tools = TestTools::new();
    let folder = make_folder(&test_tools, "notes");
    let [first, second, added] = ["A", "B", "C"].map(|name| {
        let note = folder.join(format!("DESIGN-{name}.md"));
        fs::write(&note, "# Note\n").unwrap();
        note.display().to_string()
    });
    let projects_file = test_tools.path().join("hub-projects.toml");
    let listed = format!(
        "[project.Demo]\nrepo = \"/srv/demo\"\ngoals = [\n  \"{first}\", # main design\n  \"{second}\", # roadmap\n]\n"
    );
    fs::write(&projects_file, &listed).unwrap();
    let run_both_steps = |action: &str, goal: &str| {
        let request = json!({"project": "Demo", "goal": goal, "ask": "0123456789abcdef"});
        let prepared = call_adapter_in(test_tools.path(), &folder, Prepare, action, request);
        let payload = prepared["payload"].clone();
        call_adapter_in(test_tools.path(), &folder, Run, action, payload);
        fs::read_to_string(&projects_file).unwrap()
    };

    let after_add = run_both_steps("add-goal", &added);
    let after_removing_first = run_both_steps("remove-goal", &first);
    let after_removing_last = run_both_steps("remove-goal", &added);

    assert_eq!(
        after_add,
        format!(
            "[project.Demo]\nrepo = \"/srv/demo\"\ngoals = [\n  \"{first}\", # main design\n  \"{second}\", # roadmap\n  \"{added}\",\n]\n"
        )
    );
    assert_eq!(
        after_removing_first,
        format!(
            "[project.Demo]\nrepo = \"/srv/demo\"\ngoals = [\n  \"{second}\", # roadmap\n  \"{added}\",\n]\n"
        )
    );
    assert_eq!(
        after_removing_last,
        format!("[project.Demo]\nrepo = \"/srv/demo\"\ngoals = [\n  \"{second}\", # roadmap\n]\n")
    );
}
