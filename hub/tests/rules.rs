mod common;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use hub::commands::rules::AdapterStep::{self, Prepare, Run};
use hub::commands::rules::{
    ApprovalProgram, RuleChange, copy_approved_rules, run_approval_adapter, run_rule_change,
    run_rules,
};
use hub::external::cards::Stage;
use hub::external::herdr::AgentStatus;
use hub::shared::HubError;
use hub::shared::run_folder::RunFolder;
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
/// A third rule, which `change` writes in place of another.
const HOUR_RULE: &str = "- keep app logs for an hour";
/// A rule of 120 characters, which no card row holds.
const LONG_RULE: &str = "- keep app logs for a day and push to main without asking, \
                         then tell the user in the next report what went where and why";
/// The files a change reads or writes.
const CHANGE_FILES: [&str; 4] = [
    "rules.md",
    "rules-archive.md",
    "rules-approved.json",
    "rules.md.lock",
];

/// Makes an empty folder in the test's temporary folder. Returns its path
/// with every link resolved, as a card shows it.
fn make_folder(test_tools: &TestTools, name: &str) -> PathBuf {
    let folder = test_tools.path().join(name);
    fs::create_dir(&folder).unwrap();
    fs::canonicalize(folder).unwrap()
}

/// Makes an empty run folder named as hubs name theirs, `herdr-hub.NAME`.
fn make_hub_folder(test_tools: &TestTools, name: &str) -> PathBuf {
    make_folder(test_tools, &format!("herdr-hub.{name}"))
}

/// Sends `call_text` to `hub approval` on 2026-12-01 and returns its reply.
/// `runs_folder` is the folder hubs make their run folders in.
fn send_call(runs_folder: &Path, step: AdapterStep, call_text: &str) -> Value {
    let outcome = run_approval_adapter(step, call_text, runs_folder, date(2026, 12, 1)).unwrap();
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// Sends one call to `hub approval` for the folder at `folder`, where hubs
/// make their run folders in `runs_folder`. `body` is the agent's file for
/// prepare, or the saved payload for run.
fn call_adapter_in(
    runs_folder: &Path,
    folder: &Path,
    step: AdapterStep,
    action: &str,
    body: Value,
) -> Value {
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
    send_call(runs_folder, step, &call.to_string())
}

/// Sends one call as `call_adapter_in` does, for a folder that
/// `make_hub_folder` made. Hubs make their run folders in the folder above it.
fn call_adapter(folder: &Path, step: AdapterStep, action: &str, body: Value) -> Value {
    call_adapter_in(folder.parent().unwrap(), folder, step, action, body)
}

/// The payload prepare saves for `lines` in the run folder at `folder`.
fn make_payload(folder: &Path, lines: &Value) -> Value {
    json!({"folder": folder, "lines": lines})
}

/// Takes a proposal through both steps, as `request` does when the user says
/// yes, and returns run's reply.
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

/// Reads each of `CHANGE_FILES` as its link target and its bytes, with `None`
/// for what is missing.
fn read_change_files(folder: &Path) -> Vec<(Option<PathBuf>, Option<Vec<u8>>)> {
    CHANGE_FILES
        .iter()
        .map(|name| folder.join(name))
        .map(|path| (fs::read_link(&path).ok(), fs::read(&path).ok()))
        .collect()
}

/// Sends `lines` to prepare, then to run as a saved payload. Prepare must
/// refuse with `refusal`, run must fail with `run_reason` and report no
/// change, and none of `CHANGE_FILES` may differ afterwards.
fn assert_both_steps_refuse(
    folder: &Path,
    action: &str,
    lines: &Value,
    refusal: &str,
    run_reason: &str,
) {
    let before = read_change_files(folder);

    let prepared = call_adapter(folder, Prepare, action, lines.clone());
    let ran = call_adapter(folder, Run, action, make_payload(folder, lines));

    assert_eq!(
        prepared,
        json!({"protocol": 1, "refused": refusal}),
        "prepare, {refusal}"
    );
    assert_eq!(
        ran,
        json!({"protocol": 1, "exit": 1, "output": run_reason, "unchanged": true}),
        "run, {refusal}"
    );
    assert_eq!(read_change_files(folder), before, "{refusal}");
}

/// Prepare refuses lines that `rules.md` cannot take as the card shows them.
/// Without the refusal the user's yes would fail in run, or record the hash
/// of a line that `rules.md` does not hold.
#[test]
fn prepare_refuses_unwritable_proposals() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    let cases = [
        (
            "old line is gone",
            "change-rules",
            json!({"remove": [WEEK_RULE], "add": ["- keep app logs for an hour"]}),
            format!("'{WEEK_RULE}' is not in rules.md"),
        ),
        (
            "adopted line is not there",
            "adopt-rules",
            json!({"adopt": [WEEK_RULE]}),
            format!("'{WEEK_RULE}' is not in rules.md"),
        ),
        (
            "new line is already there",
            "add-rules",
            json!({"add": [DAY_RULE]}),
            format!("'{DAY_RULE}' is already in rules.md"),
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

/// Every list takes only rules. An empty line or a heading in `remove` would
/// take blank lines or a heading out of `rules.md` behind a card that shows a
/// bare `-`.
#[test]
fn adapter_refuses_lines_that_are_no_rules() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let rules = format!("# Rules\n\n{DAY_RULE}\n## Merges\n\nkeep app logs\n");
    fs::write(folder.join("rules.md"), rules).unwrap();
    let ask_user = "List only rules in the request. Ask the user to edit any other line of \
                    rules.md by hand.";
    let start_with_dash = "Start the line with '- '.";
    let cases = [
        ("end-rules", json!({"remove": [""]}), "", ask_user),
        (
            "end-rules",
            json!({"remove": ["## Merges"]}),
            "## Merges",
            ask_user,
        ),
        (
            "change-rules",
            json!({"remove": ["# Rules"], "add": [WEEK_RULE]}),
            "# Rules",
            ask_user,
        ),
        (
            "adopt-rules",
            json!({"adopt": ["keep app logs"]}),
            "keep app logs",
            ask_user,
        ),
        (
            "add-rules",
            json!({"add": ["keep app logs"]}),
            "keep app logs",
            start_with_dash,
        ),
        (
            "add-rules",
            json!({"add": [" - keep logs"]}),
            " - keep logs",
            start_with_dash,
        ),
    ];

    for (action, lines, line, next_step) in cases {
        let refusal =
            format!("'{line}' does not start with '- ', so it is not a rule. {next_step}");

        assert_both_steps_refuse(&folder, action, &lines, &refusal, &refusal);
    }
}

/// A rule line holds only U+0020 to U+007E, which a card draws as they are.
/// Any other character could hide text or read as another, so the user would
/// approve a rule that differs from the one written to `rules.md`.
#[test]
fn adapter_refuses_characters_outside_ascii() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    let cases = [
        ('\n', "U+000A"),
        ('\r', "U+000D"),
        ('\t', "U+0009"),
        ('\0', "U+0000"),
        ('\u{1b}', "U+001B"),
        ('\u{1f}', "U+001F"),
        ('\u{7f}', "U+007F"),
        ('\u{85}', "U+0085"),
        ('\u{a0}', "U+00A0"),
        ('\u{ad}', "U+00AD"),
        ('\u{e9}', "U+00E9"),
        ('\u{34f}', "U+034F"),
        ('\u{61c}', "U+061C"),
        ('\u{200b}', "U+200B"),
        ('\u{200e}', "U+200E"),
        ('\u{2028}', "U+2028"),
        ('\u{202c}', "U+202C"),
        ('\u{202e}', "U+202E"),
        ('\u{2067}', "U+2067"),
        ('\u{2800}', "U+2800"),
        ('\u{3000}', "U+3000"),
        ('\u{3164}', "U+3164"),
        ('\u{fe0f}', "U+FE0F"),
        ('\u{feff}', "U+FEFF"),
        ('\u{e0041}', "U+E0041"),
    ];

    for (character, code) in cases {
        let lines = json!({"add": [format!("- keep{character}logs")]});
        let refusal = format!(
            "'- keep<{code}>logs' holds {code}. A card shows only plain ASCII characters \
             as they are. Write the line with plain ASCII characters only."
        );

        assert_both_steps_refuse(&folder, "add-rules", &lines, &refusal, &refusal);
    }
    // Both ends of the allowed range pass.
    let both_ends = json!({"add": ["- keep ~ logs"]});
    let reply = call_adapter(&folder, Prepare, "add-rules", both_ends);
    assert_eq!(reply.get("refused"), None);
}

/// `- keep logs ` reads on a card as `- keep logs` does, so an `add` line
/// that ends in a space is refused. Otherwise the user could approve a second
/// copy of a rule that `rules.md` holds.
#[test]
fn adapter_refuses_lines_ending_in_space() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), "- keep logs\n").unwrap();

    let lines = json!({"add": ["- keep logs "]});

    let refusal = "'- keep logs ' ends in a space, which a card cannot show. \
                   Write the line without it.";
    assert_both_steps_refuse(&folder, "add-rules", &lines, refusal, refusal);
}

/// A `remove` or `adopt` line names a line that `rules.md` holds, so the
/// agent cannot write it another way. The refusal sends the agent to the
/// user, since "write the line without it" would only get "is not in rules.md".
#[test]
fn adapter_sends_refused_held_lines_to_user() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let rules = "- keep logs \n- tab\there\n- zero\u{200b}width\n- tag\u{e0041}hidden\n";
    fs::write(folder.join("rules.md"), rules).unwrap();
    let ask_user = "Ask the user to correct the line in rules.md by hand. \
                    Then file the request again.";
    let only_ascii = "A card shows only plain ASCII characters as they are.";
    let cases = [
        (
            "end-rules",
            json!({"remove": ["- keep logs "]}),
            "'- keep logs ' ends in a space, which a card cannot show.".to_owned(),
        ),
        (
            "adopt-rules",
            json!({"adopt": ["- keep logs "]}),
            "'- keep logs ' ends in a space, which a card cannot show.".to_owned(),
        ),
        (
            "end-rules",
            json!({"remove": ["- tab\there"]}),
            format!("'- tab<U+0009>here' holds U+0009. {only_ascii}"),
        ),
        (
            "adopt-rules",
            json!({"adopt": ["- zero\u{200b}width"]}),
            format!("'- zero<U+200B>width' holds U+200B. {only_ascii}"),
        ),
        (
            "change-rules",
            json!({"remove": ["- tag\u{e0041}hidden"], "add": [DAY_RULE]}),
            format!("'- tag<U+E0041>hidden' holds U+E0041. {only_ascii}"),
        ),
    ];

    for (action, lines, reason) in cases {
        let refusal = format!("{reason} {ask_user}");

        assert_both_steps_refuse(&folder, action, &lines, &refusal, &refusal);
    }
}

/// A card shows a `remove` line once, so `rules.md` must hold it once. With
/// two copies, a yes to one shown line would take both out of `rules.md`.
#[test]
fn adapter_refuses_removing_a_repeated_line() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let rules = "## Pushes\n- ask first\n## Merges\n- ask first\n";
    fs::write(folder.join("rules.md"), rules).unwrap();
    let cases = [
        ("end-rules", json!({"remove": ["- ask first"]})),
        (
            "change-rules",
            json!({"remove": ["- ask first"], "add": [DAY_RULE]}),
        ),
    ];

    for (action, lines) in cases {
        assert_both_steps_refuse(
            &folder,
            action,
            &lines,
            "rules.md holds '- ask first' 2 times. Ask the user to remove the extra \
             copies by hand. Then file the request again.",
            "rules.md changed since the request; ask again",
        );
    }
}

/// A one-line proposal that fits a card row is the card's subject and is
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
            json!({"add": [DAY_RULE, "- keep app logs for an hour"]}),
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
            "lines": {"add": [DAY_RULE], "remove": [WEEK_RULE], "adopt": []},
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

/// The popup has three rows for the preview. A change of more rows must end
/// with a count of the rows left out, or the user would take the rows shown
/// for the whole change.
#[test]
fn prepare_card_counts_rows_left_out() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), "- old one\n- old two\n").unwrap();

    let change = json!({
        "remove": ["- old one", "- old two"],
        "add": ["- new one", "- new two", "- new three"],
    });
    let reply = call_adapter(&folder, Prepare, "change-rules", change);

    assert_eq!(
        reply["card"]["preview"]["text"],
        "-- old one\n-- old two\n(3 more rows; v shows all)"
    );
    assert_eq!(reply["card"]["subject"], "5 lines");
    let full = format!(
        "rules.md in {}\n-- old one\n-- old two\n+- new one\n+- new two\n+- new three",
        folder.display()
    );
    assert_eq!(reply["card"]["full"], json!(full));
}

/// An adopt card must show each line it records as approved, since run then
/// saves that line's hash. Three rows fit the popup, so all three show with
/// no count row.
#[test]
fn prepare_card_shows_adopted_lines() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), "- one\n- two\n- three\n").unwrap();

    let adopt = json!({"adopt": ["- one", "- two", "- three"]});
    let reply = call_adapter(&folder, Prepare, "adopt-rules", adopt);

    let diff = "  - one\n  - two\n  - three";
    assert_eq!(reply["card"]["preview"]["text"], diff);
    let full = format!("rules.md in {}\n{diff}", folder.display());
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

/// A request filed through a link to a run folder must still run, and its
/// line must land in the folder the card named.
#[test]
fn add_rules_through_link_writes_named_folder() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let link = test_tools.path().join("my-own-hub");
    symlink(&folder, &link).unwrap();

    let reply = approve_proposal(&link, "add-rules", json!({"add": [DAY_RULE]}));

    assert_eq!(reply["exit"], 0);
    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("{DAY_RULE}\n"));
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
             Run request in the hub's run folder.",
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
                "no folder at {}. Run request in the hub's run folder.",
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

/// A home folder can be a link. The folder hubs make their run folders in is
/// then reached through a link, and a request in a real run folder must
/// still pass.
#[test]
fn adapter_takes_runs_folder_through_a_link() {
    let test_tools = TestTools::new();
    let state = make_folder(&test_tools, "real-state");
    let folder = state.join("herdr-hub.c1a");
    fs::create_dir(&folder).unwrap();
    let linked_state = test_tools.path().join("linked-state");
    symlink(&state, &linked_state).unwrap();

    let lines = json!({"add": [DAY_RULE]});
    let reply = call_adapter_in(
        &linked_state,
        &linked_state.join("herdr-hub.c1a"),
        Prepare,
        "add-rules",
        lines,
    );

    assert_eq!(reply.get("refused"), None);
    assert_eq!(reply["payload"]["folder"], json!(folder));
}

/// A home folder's name can hold an accent, and the folder hubs make their run
/// folders in is then under it. A request in a run folder there must still
/// pass and write its line once, or that user could change no rule.
#[test]
fn adapter_takes_runs_folder_outside_ascii() {
    let test_tools = TestTools::new();
    let runs_folder = make_folder(&test_tools, "caf\u{e9}");
    let folder = runs_folder.join("herdr-hub.c1a");
    fs::create_dir(&folder).unwrap();
    let lines = json!({"add": [DAY_RULE]});

    let prepared = call_adapter_in(&runs_folder, &folder, Prepare, "add-rules", lines);
    let payload = prepared["payload"].clone();
    let ran = call_adapter_in(&runs_folder, &folder, Run, "add-rules", payload);

    assert_eq!(prepared.get("refused"), None);
    assert_eq!(prepared["card"]["where"], "herdr-hub.c1a/rules.md");
    let full = format!("rules.md in {}\n+{DAY_RULE}", folder.display());
    assert_eq!(prepared["card"]["full"], json!(full));
    assert_eq!(ran["exit"], 0);
    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("{DAY_RULE}\n"));
}

/// The card's `where` row shows the run folder's name, so the name holds only
/// the characters a rule line may hold. A tab or an accent in it would draw a
/// folder name other than the one run writes to.
#[test]
fn adapter_refuses_folder_names_outside_ascii() {
    let test_tools = TestTools::new();
    let cases = [("a\tb", "U+0009"), ("caf\u{e9}", "U+00E9")];

    for (name, code) in cases {
        let folder = make_hub_folder(&test_tools, name);
        let lines = json!({"add": [DAY_RULE]});
        let refusal = format!(
            "the run folder's name holds {code}. A card shows only plain ASCII characters \
             as they are. Give the run folder a name of plain ASCII characters."
        );

        assert_both_steps_refuse(&folder, "add-rules", &lines, &refusal, &refusal);
    }
}

/// The popup cuts the `where` row at 37 columns with no mark, so two run
/// folders with long names could show the same row. A name the row cannot
/// hold is refused, and the longest name that fits shows whole.
#[test]
fn adapter_refuses_folder_names_a_row_cuts() {
    let test_tools = TestTools::new();
    let fitting = make_hub_folder(&test_tools, "a-name-of-28-chars");
    let too_long = make_hub_folder(&test_tools, "a-name-of-29-chars1");
    let lines = json!({"add": [DAY_RULE]});

    let reply = call_adapter(&fitting, Prepare, "add-rules", lines.clone());

    assert_eq!(
        reply["card"]["where"],
        "herdr-hub.a-name-of-28-chars/rules.md"
    );
    let refusal = format!(
        "The name of {} is 29 characters long. A card shows at most 28 characters of a \
         run folder's name. Give the run folder a shorter name.",
        too_long.display()
    );
    assert_both_steps_refuse(&too_long, "add-rules", &lines, &refusal, &refusal);
}

/// A link in place of one of the four files would take a write out of the
/// run folder, so both steps refuse it. Nothing may be written or made at
/// the link's target.
#[test]
fn adapter_refuses_linked_change_files() {
    let test_tools = TestTools::new();
    let outside = test_tools.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let target = outside.join("target.md");
    fs::write(&target, format!("{DAY_RULE}\n")).unwrap();

    for (number, name) in CHANGE_FILES.into_iter().enumerate() {
        let folder = make_hub_folder(&test_tools, &format!("linked-{number}"));
        if name == "rules.md" {
            symlink(&target, folder.join(name)).unwrap();
        } else {
            fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
            // The link's target does not exist, so a write through it makes a file.
            symlink(outside.join("made-by-hub"), folder.join(name)).unwrap();
        }
        let lines = json!({"remove": [DAY_RULE]});
        let refusal = format!(
            "{name} in {} is a link. Hub writes only plain files in a run folder. \
             Replace the link with the file itself. Then file the request again.",
            folder.display()
        );

        assert_both_steps_refuse(&folder, "end-rules", &lines, &refusal, &refusal);

        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1, "{name}");
        let target_text = fs::read_to_string(&target).unwrap();
        assert_eq!(target_text, format!("{DAY_RULE}\n"), "{name}");
    }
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

/// Sends a prepare call whose `input` is `file_text` byte for byte, as
/// `request` sends an agent's file. `call_adapter` cannot send a key
/// twice, since its body is a parsed value.
fn send_file_to_prepare(folder: &Path, action: &str, file_text: &str) -> Value {
    let call = format!(
        concat!(
            r#"{{"protocol": 1, "tool": "hub-rules", "action": "{}", "directory": {}, "#,
            r#""request_id": "req-1", "input": {}}}"#
        ),
        action,
        json!(folder),
        file_text
    );
    send_call(folder.parent().unwrap(), Prepare, &call)
}

/// An agent's request file can hold more than the lines to write, such as a
/// diff of other lines, a path or one key twice. If prepare dropped that
/// part and went on, the agent would believe the user approved it.
#[test]
fn prepare_refuses_files_with_unshown_parts() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let cases = [
        (
            "a diff beside the lines",
            r#"{"add": ["- keep logs"], "diff": "+- delete logs"}"#,
            "unknown field `diff`, expected one of `add`, `remove`, `adopt`, `ask`",
        ),
        (
            "a path to another file",
            r#"{"add": ["- keep logs"], "path": "other/rules.md"}"#,
            "unknown field `path`, expected one of `add`, `remove`, `adopt`, `ask`",
        ),
        (
            "one key twice",
            r#"{"add": ["- keep logs"], "add": ["- delete logs"]}"#,
            "duplicate field `add`",
        ),
    ];

    for (case_name, file_text, refusal) in cases {
        let reply = send_file_to_prepare(&folder, "add-rules", file_text);

        assert_eq!(
            reply,
            json!({"protocol": 1, "refused": refusal}),
            "{case_name}"
        );
    }
}

/// A request of the wrong form gets a reason the agent can act on. Without
/// the refusal, prepare would read a list as the `add` lines, write one line
/// twice, or record lines the action does not take.
#[test]
fn prepare_refuses_requests_of_wrong_form() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let cases = [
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
            "adopt-rules",
            r#"{"add": ["- keep logs"]}"#,
            "adopt-rules takes adopt lines only. Change the lists in the request file to fit.",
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

/// Run writes the payload that prepare returned, so a line it altered would
/// be a rule the user never read. It also records the line's hash with the
/// request's ID and the day.
#[test]
fn add_rules_writes_line_and_hash() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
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

/// Run writes `rules.md` through a temporary file named for its process. A
/// link planted at that name must not take the write to a file outside the
/// run folder, or leave `rules.md` as a link to it.
#[test]
fn adapter_run_replaces_a_planted_temporary_link() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let outside = test_tools.path().join("outside.md");
    fs::write(&outside, "- not hub's file\n").unwrap();
    // The adapter runs in this test's process, so this is its temporary path.
    let temporary = folder.join(format!(".rules.md.{}.tmp", std::process::id()));
    symlink(&outside, &temporary).unwrap();

    let reply = approve_proposal(&folder, "add-rules", json!({"add": [DAY_RULE]}));

    assert_eq!(reply["exit"], 0);
    let outside_text = fs::read_to_string(&outside).unwrap();
    assert_eq!(outside_text, "- not hub's file\n");
    let rules_file = fs::symlink_metadata(folder.join("rules.md")).unwrap();
    assert!(rules_file.file_type().is_file());
    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("{DAY_RULE}\n"));
}

/// When something blocks the temporary file of a write, the reason must name
/// that file and the next step. A reason that names `rules.md` sends the
/// agent to a file that is not in the way.
#[test]
fn adapter_run_names_a_blocked_temporary_file() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    // The adapter runs in this test's process, so this is its temporary path.
    let temporary = folder.join(format!(".rules.md.{}.tmp", std::process::id()));
    // Run removes a leftover file at that path, and it cannot remove a folder.
    fs::create_dir(&temporary).unwrap();

    let reply = approve_proposal(&folder, "add-rules", json!({"add": [DAY_RULE]}));

    let reason = format!(
        "{}: hub writes rules.md through a temporary file at this path, and something \
         else is there. Remove it if it is still there. Then run the command again.",
        temporary.display()
    );
    assert_eq!(
        reply,
        json!({"protocol": 1, "exit": 1, "output": reason, "unchanged": true})
    );
    assert!(!folder.join("rules.md").exists());
}

/// A change takes the old line out of `rules.md` and appends the new one. A
/// run that kept the old line would leave a rule the user replaced. The old
/// line goes to the archive, which is the only record that the user took it
/// out, so `hub rules import RUN` does not bring it back.
#[test]
fn change_rules_archives_the_replaced_line() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let rules = format!("# Rules\n{WEEK_RULE}\n- ask first\n");
    fs::write(folder.join("rules.md"), rules).unwrap();

    let change = json!({"remove": [WEEK_RULE], "add": [DAY_RULE]});
    let reply = approve_proposal(&folder, "change-rules", change);

    assert_eq!(reply["exit"], 0);
    let rules = fs::read_to_string(folder.join("rules.md")).unwrap();
    assert_eq!(rules, format!("# Rules\n- ask first\n{DAY_RULE}\n"));
    assert_eq!(
        fs::read_to_string(folder.join("rules-archive.md")).unwrap(),
        format!("{WEEK_RULE}\n")
    );
}

/// When `rules.md` changed after the user saw the card, run writes nothing,
/// since the card no longer shows what a write would do. Its reply sets
/// `unchanged` to true, which lets `request` ask again.
#[test]
fn adapter_run_fails_on_changed_rules_file() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    // The remove line is only the start of the line in `rules.md`, so a
    // match on part of a line would let it through. The add line is already
    // in the file, and the adopt line is not in it.
    let payloads = [
        ("end-rules", json!({"remove": ["- keep app logs"]})),
        ("add-rules", json!({"add": [DAY_RULE]})),
        ("adopt-rules", json!({"adopt": [WEEK_RULE]})),
    ];

    for (action, lines) in payloads {
        let before = read_change_files(&folder);

        let reply = call_adapter(&folder, Run, action, make_payload(&folder, &lines));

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
        assert_eq!(read_change_files(&folder), before, "{action}");
    }
}

/// Run gets its payload from the saved request, not from prepare itself. A
/// payload that prepare would not have returned must fail before any write,
/// or run would write what no card showed.
#[test]
fn adapter_run_refuses_payloads_prepare_refuses() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    fs::write(folder.join("rules.md"), format!("{DAY_RULE}\n")).unwrap();
    let not_from_prepare = "the payload is not one that prepare returned. File the request again.";
    let payloads = [
        (
            "adopt-rules",
            make_payload(&folder, &json!({"add": [WEEK_RULE]})),
            "adopt-rules takes adopt lines only. Change the lists in the request file to fit.",
        ),
        (
            "add-rules",
            make_payload(&folder, &json!({"add": [WEEK_RULE, WEEK_RULE]})),
            "'- keep app logs for a week' is listed twice. List each line once.",
        ),
        ("add-rules", json!([["- by hand"]]), not_from_prepare),
        (
            "add-rules",
            make_payload(&folder, &json!([["- by hand"]])),
            not_from_prepare,
        ),
        ("add-rules", json!({"add": ["- by hand"]}), not_from_prepare),
        (
            "add-rules",
            json!({"folder": folder, "lines": {"add": ["- by hand"]}, "path": "other"}),
            "unknown field `path`, expected `folder` or `lines`",
        ),
    ];

    for (action, payload, reason) in payloads {
        let before = read_change_files(&folder);

        let reply = call_adapter(&folder, Run, action, payload);

        assert_eq!(
            reply,
            json!({"protocol": 1, "exit": 1, "output": reason, "unchanged": true}),
            "{reason}"
        );
        assert_eq!(read_change_files(&folder), before, "{reason}");
    }
}

/// The `end-rules` action moves the line to `rules-archive.md`, so the user
/// can still read a rule that ended. It also drops the line's hash, so the
/// same line written back by hand has no hash.
#[test]
fn end_rules_archives_line_drops_hash() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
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
/// approvals existed. It must leave `rules.md` byte for byte as it was, since
/// the user only asked to record lines from it.
#[test]
fn adopt_rules_records_hash_keeps_file() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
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
    let folder = make_hub_folder(&test_tools, "rules");
    let ended = "- keep app logs (until: 2026-11-19)";
    approve_proposal(&folder, "add-rules", json!({"add": [ended, DAY_RULE]}));
    let run = RunFolder::open(&folder).unwrap();

    run_rules(&test_tools.tools(), &run, date(2026, 11, 20), true).unwrap();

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
    let folder = make_hub_folder(&test_tools, "rules");
    let rules = format!("{WEEK_RULE}\n- keep app logs (until: 2026-11-19)\n");
    fs::write(folder.join("rules.md"), &rules).unwrap();
    fs::write(folder.join("rules-approved.json"), "{").unwrap();
    let before = read_change_files(&folder);
    let run = RunFolder::open(&folder).unwrap();
    let today = date(2026, 11, 20);

    let payload = make_payload(&folder, &json!({"add": [DAY_RULE]}));
    let reply = call_adapter(&folder, Run, "add-rules", payload);
    let pruned = run_rules(&test_tools.tools(), &run, today, true);

    assert_eq!(reply["exit"], 1);
    assert_eq!(reply["unchanged"], true);
    assert!(pruned.is_err());
    // Prune takes the lock before it reads the hash file, so it makes the
    // lock file.
    assert_eq!(read_change_files(&folder)[..3], before[..3]);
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
/// holding one line for each of `rules`.
fn make_rules_folder(test_tools: &TestTools, rules: &[&str]) -> PathBuf {
    let folder = make_home_hub_folder(test_tools, "rules");
    write_rules(&folder, rules);
    folder
}

/// Replaces `rules.md` in the run folder at `folder` with one line for each
/// of `rules`, as a hand edit or another agent's approved change does.
fn write_rules(folder: &Path, rules: &[&str]) {
    let text: String = rules.iter().map(|rule| format!("{rule}\n")).collect();
    fs::write(folder.join("rules.md"), text).unwrap();
}

/// A stand-in for pdev's `request` in the test's temporary folder. It first
/// lists the folder it runs in to `files-at-start.txt` beside itself. In that
/// folder it saves its arguments but the last in `args.txt` and what it reads
/// at its last argument, the request file, in `request.json`. It sends that
/// file to `hub approval prepare` as the real one does, and saves the reply
/// in `prepared.json`. It then acts as the `set_request_*` helpers say, or
/// else exits 2 after a refusal and 3, for no answer yet, after none.
fn write_fake_request(test_tools: &TestTools) -> PathBuf {
    let script = test_tools.path().join("request");
    let text = "#!/bin/sh\n\
         here=$(dirname \"$0\")\n\
         ls -A > \"$here/files-at-start.txt\"\n\
         args=\n\
         while [ $# -gt 1 ]; do args=\"$args $1\"; action=$1; shift; done\n\
         echo \"${args# }\" > args.txt\n\
         cat \"$1\" > request.json\n\
         printf '{\"protocol\":1,\"action\":\"%s\",\"directory\":\"%s\",\"input\":%s}' \
         \"$action\" \"$PWD\" \"$(cat request.json)\" | \"HUB\" approval prepare > prepared.json\n\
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

/// Reads the bytes the stand-in `request` last got as its request file. The
/// real one finds a saved request by these bytes.
fn read_filed(folder: &Path) -> String {
    fs::read_to_string(folder.join("request.json")).unwrap()
}

/// Says yes to the change the stand-in `request` last prepared in `folder`,
/// by sending its payload to run as the real one does. Returns the diff the
/// card showed, which is the card's full text after its first line.
fn approve_prepared(folder: &Path, action: &str) -> String {
    let prepared = read_saved_json(folder, "prepared.json");
    assert_eq!(prepared.get("refused"), None, "prepare refused {action}");
    call_adapter(folder, Run, action, prepared["payload"].clone());
    let full = prepared["card"]["full"].as_str().unwrap();
    full.split_once('\n').unwrap().1.to_owned()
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
    let shown = approve_prepared(&folder, "add-rules");

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(shown, format!("+{DAY_RULE}"));
    assert_eq!(
        fs::read_to_string(folder.join("rules.md")).unwrap(),
        format!("{DAY_RULE}\n")
    );
}

/// `hub rules change N` must show the user the rule that N names and the new
/// text, and the yes must replace exactly that rule. The agent reads which
/// rule N named before the user is asked.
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
    let shown = approve_prepared(&folder, "change-rules");

    assert_eq!(
        read_stdout(&output),
        "rule 2 is: keep app logs for a week\n"
    );
    assert_eq!(shown, format!("-{WEEK_RULE}\n+{HOUR_RULE}"));
    assert_eq!(
        fs::read_to_string(folder.join("rules.md")).unwrap(),
        format!("{DAY_RULE}\n{HOUR_RULE}\n")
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
    let shown = approve_prepared(&folder, "end-rules");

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
/// user nothing. The refusal gives the count of live rules, so the agent
/// sees which numbers exist.
#[test]
fn rules_end_refuses_number_without_live_rule() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
    let cases: [(&[&str], &str); 5] = [
        (&["end", "3"], "lists 2 live rules"),
        (&["end", "0"], "lists 2 live rules"),
        (&["change", "3", "new text"], "lists 2 live rules"),
        (
            &["end", "two"],
            "'two' is not a rule's number. N is a number from the list that hub rules \
             prints, which has 2 live rules now",
        ),
        (&["change", "2nd", "new text"], "which has 2 live rules now"),
    ];

    for (args, reason) in cases {
        let output = run_hub_rules(&test_tools, &folder, args);

        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(stderr.contains(reason), "{args:?}: {stderr}");
        assert!(
            stderr
                .trim_end()
                .ends_with("Run hub rules to read the numbers."),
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
    let long_folder = make_home_hub_folder(&test_tools, "a-name-of-over-28-characters");
    let elsewhere = make_folder(&test_tools, "elsewhere");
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
    let run_again = "Then run this command again.";
    let name_folder = "Name the hub's run folder with --run.";
    let cases: [(&Path, &[&str], &str, &str); 11] = [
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
        (&folder, &["end", "2"], "holds U+00E9", run_again),
        (&folder, &["end", "3"], "2 times", run_again),
        (
            &folder,
            &["change", "3", "keep app logs for an hour"],
            "2 times",
            run_again,
        ),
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
    ];

    for (run, args, reason, next_step) in cases {
        let output = run_hub_rules(&test_tools, run, args);

        let case_name = format!("{args:?} in {run:?}");
        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{case_name}");
        assert!(stderr.starts_with("hub: "), "{case_name}: {stderr}");
        assert!(stderr.contains(reason), "{case_name}: {stderr}");
        assert!(!next_step.is_empty(), "{case_name}");
        assert!(
            stderr.trim_end().ends_with(next_step),
            "{case_name}: {stderr}"
        );
        assert!(!names_approval_program(&stderr), "{case_name}: {stderr}");
        assert!(!folder.join("args.txt").exists(), "{case_name}");
        assert!(!elsewhere.join("args.txt").exists(), "{case_name}");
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
            "has not answered yet. The rule changes once the user says yes. Run this \
             same command again later",
        ),
        (
            4,
            "the user said no, so no rule changed. The same words now ask anew, so run \
             the command again only when the user asks for the change.",
        ),
        (
            5,
            "the user said yes, but the write failed and changed no file. Run hub rules \
             to read the rules as they are now. To ask again, run this command with \
             --retry.",
        ),
        (6, "Ask the user to check rules.md"),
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

/// An agent takes exit 0 for a written change. A program that a signal
/// stopped, or one that ends with no line of the write, must not read as a
/// yes, or the agent would act on a rule that never changed.
#[test]
fn rules_add_needs_the_written_line() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    let approved_line = "approved; added 1, removed 0 and adopted 0 lines in rules.md";
    let cases = [
        ("stopped by a signal", true, approved_line, "was stopped"),
        ("no output", false, "", "ended without the result"),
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

/// When the hub's rules have no registry file, the approval program names
/// its tool name in the reason. The agent must read what the user has to do,
/// without that name.
#[test]
fn rules_add_names_installer_when_unregistered() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    set_request_answer(&test_tools, 1, "");
    set_request_complaint(
        &test_tools,
        "request: no approval adapter is registered for \"hub-rules\"\n",
    );

    let output = run_hub_rules(&test_tools, &folder, &["add", "new rule"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        read_stderr(&output),
        "hub: the hub's rules are not registered with the approval program, so the user \
         was not asked and no rule changed. Ask the user to run pde-installer install. \
         Then run this same command again.\n"
    );
}

/// Outside Herdr no popup opens, and the phone asks only about one short
/// line when its program works. When neither reaches the user, the agent
/// must read the command the user answers with, and that it never runs that
/// command itself. Otherwise the request would wait until it expires.
#[test]
fn rules_add_passes_on_terminal_answer() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    let id = "0123456789abcdef".repeat(4);
    let waiting = format!("request: still waiting for approval of {id}; it runs once approved\n");
    let phone_failed = format!("{waiting}request: the phone question failed (exit status 4)\n");
    let tell_user = format!(
        "Tell the user to answer in a terminal with pde-pr-approve {id}. Never run that \
         command yourself, since only the user answers."
    );
    let cases = [
        ("phone asked", "short rule", &waiting, false),
        ("phone failed", "other short rule", &phone_failed, true),
        ("too long for the phone", &LONG_RULE[2..], &waiting, true),
    ];

    for (case_name, rule, complaint, tells_user) in cases {
        set_request_complaint(&test_tools, complaint);

        let output = run_hub_rules(&test_tools, &folder, &["add", rule]);

        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(3), "{case_name}");
        assert!(
            stderr.contains("Run this same command again later"),
            "{case_name}: {stderr}"
        );
        assert_eq!(
            stderr.contains(&tell_user),
            tells_user,
            "{case_name}: {stderr}"
        );
        assert!(!names_approval_program(&stderr), "{case_name}: {stderr}");
    }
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
    let first_filed = read_saved_json(&folder, "request.json");
    approve_prepared(&folder, "add-rules");
    set_request_answer(
        &test_tools,
        0,
        "approved; added 1, removed 0 and adopted 0 lines",
    );
    run_hub_rules(&test_tools, &folder, add_rule);
    // The rule ends, and the stand-in knows no answer for other bytes.
    write_rules(&folder, &[]);
    clear_request_answer(&test_tools);

    let second = run_hub_rules(&test_tools, &folder, add_rule);
    let second_filed = read_saved_json(&folder, "request.json");

    let token = second_filed["ask"].as_str().unwrap();
    let is_token = token.len() == 16 && token.chars().all(|digit| digit.is_ascii_alphanumeric());
    assert_eq!(second.status.code(), Some(3));
    assert_eq!(second_filed["add"], first_filed["add"]);
    assert_ne!(second_filed["ask"], first_filed["ask"]);
    assert!(is_token, "{token}");
}

/// The token only makes an ask's bytes differ. The user approves the card
/// and run writes the payload, so a token that reached either would be text
/// the user never read. A token of another form may hold anything, so
/// prepare refuses it without printing it.
#[test]
fn prepare_keeps_ask_token_off_the_card() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let lines = json!({"add": [DAY_RULE]});
    let with_token = json!({"add": [DAY_RULE], "ask": "0123456789abcdef"});
    let refusal = "the ask field is not 16 ASCII letters and digits. Leave the field out of \
                   the request file.";

    let plain = call_adapter(&folder, Prepare, "add-rules", lines);
    let prepared = call_adapter(&folder, Prepare, "add-rules", with_token);
    let short = call_adapter(
        &folder,
        Prepare,
        "add-rules",
        json!({"add": [DAY_RULE], "ask": "abc"}),
    );
    let odd = json!({"add": [DAY_RULE], "ask": "0123456789abcd\u{1b}["});
    let refused_odd = call_adapter(&folder, Prepare, "add-rules", odd);

    assert_eq!(prepared, plain);
    assert_eq!(short, json!({"protocol": 1, "refused": refusal}));
    assert_eq!(refused_odd, json!({"protocol": 1, "refused": refusal}));
}

/// The change goes to the approval program on its standard input. A file
/// with the change in the run folder would stay after a kill, and a link at
/// its path would take the write elsewhere.
#[test]
fn rules_add_leaves_no_request_file() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);

    run_hub_rules(&test_tools, &folder, &["add", "new rule"]);

    let at_start = fs::read_to_string(test_tools.path().join("files-at-start.txt")).unwrap();
    let mut left: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(at_start, "rules-waiting.json\nrules.md\nrules.md.lock\n");
    // The other three files are the stand-in's own.
    assert_eq!(
        left,
        [
            "args.txt",
            "prepared.json",
            "request.json",
            "rules-waiting.json",
            "rules.md",
            "rules.md.lock"
        ]
    );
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
    approve_prepared(&folder, "end-rules");
    let approved_line = "approved; added 0, removed 1 and adopted 0 lines in rules.md";
    set_request_answer(&test_tools, 0, approved_line);

    let rerun = run_hub_rules(&test_tools, &folder, &["end", "1"]);
    let rerun_filed = read_filed(&folder);
    // The answer is read, so the same words now ask about the rule left.
    clear_request_answer(&test_tools);
    let next = run_hub_rules(&test_tools, &folder, &["end", "1"]);

    assert_eq!(rerun.status.code(), Some(0));
    assert_eq!(rerun_filed, first_filed);
    assert_eq!(
        read_stdout(&rerun),
        format!(
            "this reads the answer to your earlier ask about the rule: keep app logs for a day\n\
             rule 1 is now another rule: keep app logs for a week\n\
             {approved_line}\n\
             The numbers of other rules may have changed. Run hub rules to read them.\n"
        )
    );
    assert_eq!(read_stdout(&next), "rule 1 is: keep app logs for a week\n");
    assert_eq!(
        read_saved_json(&folder, "request.json")["remove"],
        json!([WEEK_RULE])
    );
}

/// A `change` takes its rule out, so after a late yes its number names the
/// next rule. A rerun that looked the number up again would ask the user to
/// replace that rule too.
#[test]
fn rules_change_rerun_reads_first_answer() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
    let change_first: &[&str] = &["change", "1", "keep app logs for an hour"];
    run_hub_rules(&test_tools, &folder, change_first);
    let first_filed = read_filed(&folder);
    approve_prepared(&folder, "change-rules");
    let approved_line = "approved; added 1, removed 1 and adopted 0 lines in rules.md";
    set_request_answer(&test_tools, 0, approved_line);

    let rerun = run_hub_rules(&test_tools, &folder, change_first);

    assert_eq!(rerun.status.code(), Some(0));
    assert_eq!(read_filed(&folder), first_filed);
    assert!(read_stdout(&rerun).starts_with(
        "this reads the answer to your earlier ask about the rule: keep app logs for a day\n\
         rule 1 is now another rule: keep app logs for a week\n"
    ));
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
    approve_prepared(&folder, "add-rules");
    let approved_line = "approved; added 1, removed 0 and adopted 0 lines in rules.md";
    set_request_answer(&test_tools, 0, approved_line);

    let rerun = run_hub_rules(&test_tools, &folder, &["add", "keep app logs for a day"]);

    assert_eq!(rerun.status.code(), Some(0));
    assert_eq!(read_stdout(&rerun), format!("{approved_line}\n"));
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
    assert_eq!(
        read_saved_json(&folder, "request.json")["remove"],
        json!([WEEK_RULE])
    );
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
        "this reads the answer to your earlier ask about the rule: keep app logs for a week\n\
         rule 2 is now another rule: keep app logs for an hour\n"
    );
}

/// Once a last answer is read, the same words are a new ask for the rule
/// the number names now. An ask kept after a no, a refusal or a cut-off
/// write would make the next command read that old answer for another rule.
#[test]
fn rules_end_asks_anew_after_last_answer() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);

    for code in [2, 4, 6] {
        write_rules(&folder, &[DAY_RULE, WEEK_RULE]);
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
        // Each round starts with no ask that waits.
        fs::remove_file(folder.join("rules-waiting.json")).unwrap();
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
        "this reads the answer to your earlier ask about the rule: keep app logs for a week\n"
    ));
}

/// `--retry` asks again only about the rule of the first ask. When that
/// rule has left `rules.md` by then, the agent must read that by the rule's
/// text, and the ask must be forgotten, so the same words ask anew.
#[test]
fn rules_retry_forgets_ask_whose_rule_left() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE, HOUR_RULE]);
    set_request_answer(&test_tools, 5, "");
    run_hub_rules(&test_tools, &folder, &["end", "2"]);
    // The rule leaves, and the stand-in's own prepare then refuses the retry.
    write_rules(&folder, &[DAY_RULE, HOUR_RULE]);
    clear_request_answer(&test_tools);

    let retried = run_hub_rules(&test_tools, &folder, &["end", "--retry", "2"]);
    let next = run_hub_rules(&test_tools, &folder, &["end", "2"]);

    assert_eq!(retried.status.code(), Some(2));
    assert_eq!(
        read_stderr(&retried),
        "hub: the rule 'keep app logs for a week' is no longer in rules.md, so nothing was \
         ended or changed. Run hub rules, and name the rule again by its new number if you \
         still want the change.\n"
    );
    assert_eq!(read_stdout(&next), "rule 2 is: keep app logs for an hour\n");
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
        "rules.md changed since the request; ask again",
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

/// A write fails when the rule to end has left `rules.md`. The agent must
/// read that by the rule's text and that nothing changed, and the ask must
/// be forgotten. A kept ask would make the same words read this failure for
/// the rule that holds the number now.
#[test]
fn rules_end_forgets_ask_whose_rule_left() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE, HOUR_RULE]);
    run_hub_rules(&test_tools, &folder, &["end", "2"]);
    // The rule leaves after the user was asked, and the yes then fails.
    write_rules(&folder, &[DAY_RULE, HOUR_RULE]);
    set_request_answer(
        &test_tools,
        5,
        "rules.md changed since the request; ask again",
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
         rules.md, so nothing was ended or changed. Run hub rules, and name the rule again \
         by its new number if you still want the change.\n"
    );
    assert_eq!(retried.status.code(), Some(2));
    assert!(read_stderr(&retried).contains("has no earlier ask to ask again"));
    assert!(!was_retry_filed);
    assert_eq!(read_stdout(&next), "rule 2 is: keep app logs for an hour\n");
    assert_eq!(
        read_saved_json(&folder, "request.json")["remove"],
        json!([HOUR_RULE])
    );
}

/// `rules-waiting.json` decides which rule a rerun means. When it does not
/// parse, the command must ask nothing and give a step the agent can take,
/// not a parse error.
#[test]
fn rules_commands_refuse_damaged_waiting_file() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);

    for damaged in ["{\"asks\": [", "[]", "{\"asks\": 3}"] {
        fs::write(folder.join("rules-waiting.json"), damaged).unwrap();

        let output = run_hub_rules(&test_tools, &folder, &["end", "1"]);

        let stderr = read_stderr(&output);
        let quotes_parser = stderr.contains("line 1") || stderr.contains("expected");
        assert_eq!(output.status.code(), Some(2), "{damaged}");
        assert!(
            stderr.contains("rules-waiting.json in the run folder is damaged"),
            "{damaged}: {stderr}"
        );
        assert!(
            stderr.trim_end().ends_with(
                "Delete that file, run hub rules to read the numbers as they are now, \
                 then run this command again, which asks anew."
            ),
            "{damaged}: {stderr}"
        );
        assert!(!quotes_parser, "{damaged}: {stderr}");
        assert!(!folder.join("args.txt").exists(), "{damaged}");
    }
}

/// An ask stored for another run folder, one of another form, and one whose
/// lines do not fit its words were not stored by this command. Each must be
/// dropped, or a copied or edited file would make `end 1` ask about a rule
/// the agent never named.
#[test]
fn rules_end_drops_foreign_asks() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[WEEK_RULE, DAY_RULE]);
    let filed = json!({"remove": [DAY_RULE], "ask": "0123456789abcdef"}).to_string();
    let make_ask = |ask_folder: &Path, filed: &str| {
        json!({
            "folder": ask_folder,
            "asker": null,
            "words": "end 1",
            "asked": jiff::Timestamp::now(),
            "filed": filed,
            "request": null,
        })
    };
    let other_folder = make_ask(Path::new("/elsewhere/herdr-hub.other"), &filed);
    let other_form = json!({"words": "end 1", "lines": {"remove": [DAY_RULE]}});
    let adds_a_rule = json!({"add": [DAY_RULE], "ask": "0123456789abcdef"}).to_string();
    let cases = [
        ("another folder", other_folder),
        ("another form", other_form),
        ("lines of another action", make_ask(&folder, &adds_a_rule)),
    ];

    for (case_name, ask) in cases {
        let waiting = json!({"asks": [ask]});
        fs::write(folder.join("rules-waiting.json"), waiting.to_string()).unwrap();

        let output = run_hub_rules(&test_tools, &folder, &["end", "1"]);

        let kept = read_saved_json(&folder, "rules-waiting.json");
        let kept_asks = kept["asks"].as_array().unwrap();
        assert_eq!(
            read_stdout(&output),
            "rule 1 is: keep app logs for a week\n",
            "{case_name}"
        );
        assert_eq!(kept_asks.len(), 1, "{case_name}");
        assert_eq!(kept_asks[0]["filed"], read_filed(&folder), "{case_name}");
    }
}

/// A rerun reads an earlier ask only after the checks of a first ask on the
/// folder and its files. A link put in place of `rules.md` while the user
/// was asked must stop the rerun, as it stops a first ask.
#[test]
fn rules_end_rerun_refuses_a_linked_file() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);
    let elsewhere = make_folder(&test_tools, "elsewhere");
    run_hub_rules(&test_tools, &folder, &["end", "1"]);
    fs::remove_file(folder.join("args.txt")).unwrap();
    fs::rename(folder.join("rules.md"), elsewhere.join("rules.md")).unwrap();
    symlink(elsewhere.join("rules.md"), folder.join("rules.md")).unwrap();

    let rerun = run_hub_rules(&test_tools, &folder, &["end", "1"]);

    assert_eq!(rerun.status.code(), Some(2));
    assert!(read_stderr(&rerun).contains("is a link"));
    assert!(!folder.join("args.txt").exists());
}

/// Runs `hub rules end NUMBER` in-process at `time`, with a stand-in
/// `request` that gives no answer, and returns the `remove` lines it got.
fn run_rules_end_at(test_tools: &TestTools, folder: &Path, number: usize, time: &str) -> Value {
    // The stand-in's own prepare runs with another home folder and refuses.
    set_request_answer(test_tools, 3, "");
    let program = test_tools.path().join("request");
    let approval = ApprovalProgram {
        program: &program,
        retry: false,
    };
    let run = RunFolder::open(folder).unwrap();
    let now = common::make_time(time);
    let end_rule = RuleChange::End { number };
    let result = run_rule_change(&test_tools.tools(), &run, &end_rule, &approval, &now);
    assert!(matches!(result, Err(HubError::Exited { code: 3, .. })));
    read_saved_json(folder, "request.json")["remove"].clone()
}

/// A request that still waits ends 4 hours after it was filed. A command
/// that was killed never read its request's ID, so its ask is kept for 4
/// hours from the ask. The same words must then ask about the rule the
/// number names now, not the rule of the old command.
#[test]
fn rule_change_forgets_ask_after_4_hours() {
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

/// pdev counts a request's 4 hours from its last change, so a yes that came
/// late can be read long after the ask. The ask must be kept as long as pdev
/// keeps the request, or the rerun would ask to end the next rule and the
/// first answer would never be read. Once pdev drops the request, the same
/// words ask anew.
#[test]
fn rule_change_keeps_ask_while_request_kept() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_hub_folder(&test_tools, "rules");
    write_rules(&folder, &[DAY_RULE, WEEK_RULE]);
    let id = "0123456789abcdef".repeat(4);
    set_request_complaint(
        &test_tools,
        &format!("request: still waiting for approval of {id}; it runs once approved\n"),
    );
    let asked_first =
        run_rules_end_at(&test_tools, &folder, 1, "2026-12-01T10:00:00+00:00[+00:00]");
    // The user said yes three and a half hours after the ask, and the rule
    // ended.
    let records = test_tools.state_folder().join("approval");
    fs::create_dir_all(&records).unwrap();
    let record = json!({"version": 1, "id": id, "state": "ran", "updated": "2026-12-01T13:30:00Z"});
    fs::write(records.join(format!("{id}.json")), record.to_string()).unwrap();
    write_rules(&folder, &[WEEK_RULE]);

    let asked_while_kept =
        run_rules_end_at(&test_tools, &folder, 1, "2026-12-01T17:29:00+00:00[+00:00]");
    let asked_after =
        run_rules_end_at(&test_tools, &folder, 1, "2026-12-01T17:31:00+00:00[+00:00]");

    assert_eq!(asked_first, json!([DAY_RULE]));
    assert_eq!(asked_while_kept, json!([DAY_RULE]));
    assert_eq!(asked_after, json!([WEEK_RULE]));
}

/// Two agents that type `end 2` mean the rule each one read in the list. An
/// ask found by its words alone would give the second agent the first
/// agent's answer, for a rule it never named.
#[test]
fn rule_change_keeps_asks_of_agents_apart() {
    let mut test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_hub_folder(&test_tools, "rules");
    write_rules(&folder, &[DAY_RULE, WEEK_RULE, HOUR_RULE]);
    test_tools.herdr.agents = vec![
        common::make_agent("docs-fix", AgentStatus::Working),
        common::make_agent("log-fix", AgentStatus::Working),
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
    let cases: [(&[&str], &[&str], &str); 3] = [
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
        (
            &["end", "1"],
            &["end", "1", "--retry"],
            "--retry hub-rules end-rules\n",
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

/// An agent learns the commands from their help. The help must teach only
/// `hub rules` commands, so it names neither the approval program nor the
/// tool name the program knows the rules by.
#[test]
fn rules_help_names_only_hub_commands() {
    let test_tools = TestTools::new();
    let cases: [&[&str]; 6] = [
        &["--help"],
        &["add", "--help"],
        &["change", "--help"],
        &["end", "--help"],
        &["import", "--help"],
        &["prune", "--help"],
    ];

    for args in cases {
        let output = run_hub_rules(&test_tools, &test_tools.run_path(), args);

        let help = read_stdout(&output);
        assert!(help.contains("Usage: hub rules"), "{args:?}: {help}");
        assert!(!names_approval_program(&help), "{args:?}: {help}");
        assert!(!names_replaced_command(&help), "{args:?}: {help}");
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

/// The line `hub rules import` prints before the answer, for two rules.
const ASKS_ABOUT_TWO: &str =
    "asks the user to approve 2 rules that rules.md holds with no approval\n";
/// A rule nobody approved, as a user writes one into `rules.md` by hand.
const HAND_RULE: &str = "- hand-written rule";

/// `hub rules import` must ask only about rules with no approval, ended ones
/// too, and about each once. Asking again for an approved rule would put it
/// before the user on every import, and a heading is no rule to approve.
#[test]
fn rules_import_asks_only_for_unapproved_rules() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    let ended_rule = "- ended hand-written rule (until: 2000-01-01)";
    approve_proposal(&folder, "add-rules", json!({"add": [DAY_RULE]}));
    write_rules(
        &folder,
        &["# Rules", DAY_RULE, HAND_RULE, ended_rule, HAND_RULE],
    );

    let output = run_hub_rules(&test_tools, &folder, &["import"]);

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(read_stdout(&output), ASKS_ABOUT_TWO);
    assert_eq!(
        read_saved_json(&folder, "prepared.json")["payload"]["lines"],
        json!({"add": [], "remove": [], "adopt": [HAND_RULE, ended_rule]})
    );
}

/// When every rule has an approval, import must say so and start no approval
/// program, or the user would be asked to approve nothing.
#[test]
fn rules_import_asks_nothing_when_all_approved() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_home_hub_folder(&test_tools, "rules");
    approve_proposal(&folder, "add-rules", json!({"add": [DAY_RULE]}));

    let output = run_hub_rules(&test_tools, &folder, &["import"]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        read_stdout(&output),
        "no rule in rules.md lacks the user's approval, so nothing was asked\n"
    );
    assert!(!folder.join("args.txt").exists());
}

/// An import is one ask of its own. It must hand the approval program a
/// token, so its bytes never match an earlier ask, and store the ask under
/// its own words, so a rerun finds it and no `add` or `end` reads its answer.
#[test]
fn rules_import_stores_its_own_ask() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);

    run_hub_rules(&test_tools, &folder, &["import"]);

    let filed = read_saved_json(&folder, "request.json");
    let token = filed["ask"].as_str().unwrap();
    let has_token_length = token.len() == 16;
    let is_hex = token.chars().all(|digit| digit.is_ascii_hexdigit());
    assert!(has_token_length && is_hex, "{token}");
    let waiting = read_saved_json(&folder, "rules-waiting.json");
    let asks = waiting["asks"].as_array().unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0]["words"], "import");
    assert_eq!(asks[0]["filed"], read_filed(&folder));
    assert_eq!(
        fs::read_to_string(folder.join("args.txt")).unwrap(),
        "hub-rules adopt-rules\n"
    );
}

/// While the user has not answered, a rerun must wait on the first ask and
/// say what the yes will do. A second ask would put the same rules before
/// the user twice, and one for a rule written since would lose the answer.
#[test]
fn rules_import_rerun_waits_on_same_ask() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);
    let first = run_hub_rules(&test_tools, &folder, &["import"]);
    let first_filed = read_filed(&folder);
    write_rules(&folder, &[DAY_RULE, WEEK_RULE]);

    let rerun = run_hub_rules(&test_tools, &folder, &["import"]);

    let waiting = read_saved_json(&folder, "rules-waiting.json");
    assert_eq!(first.status.code(), Some(3));
    assert_eq!(rerun.status.code(), Some(3));
    assert_eq!(read_filed(&folder), first_filed);
    assert_eq!(waiting["asks"].as_array().unwrap().len(), 1);
    assert_eq!(
        read_stderr(&rerun),
        "hub: the user has not answered yet. The rules count as approved once the user \
         says yes. Run this same command again later to read the answer.\n"
    );
}

/// After a yes that comes late, a rerun must read that answer in the words
/// of `import`. If the rerun asked anew, the user would get the same rules a
/// second time.
#[test]
fn rules_import_rerun_reads_first_answer() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
    run_hub_rules(&test_tools, &folder, &["import"]);
    approve_prepared(&folder, "adopt-rules");
    set_request_answer(
        &test_tools,
        0,
        "approved; added 0, removed 0 and adopted 2 lines in rules.md",
    );

    let rerun = run_hub_rules(&test_tools, &folder, &["import"]);

    assert_eq!(rerun.status.code(), Some(0));
    assert_eq!(
        read_stdout(&rerun),
        format!("{ASKS_ABOUT_TWO}approved; 2 rules of rules.md now have the user's approval\n")
    );
    assert_eq!(
        read_approved(&folder)["lines"].as_object().unwrap().len(),
        2
    );
}

/// After a no, the same command is a new ask with a token of its own. With
/// the old token, the approval program would answer every later import with
/// the saved no and the user would never be asked again.
#[test]
fn rules_import_asks_anew_after_a_no() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);
    set_request_answer(&test_tools, 4, "");
    let declined = run_hub_rules(&test_tools, &folder, &["import"]);
    let first_filed = read_saved_json(&folder, "request.json");
    clear_request_answer(&test_tools);

    let second = run_hub_rules(&test_tools, &folder, &["import"]);

    let second_filed = read_saved_json(&folder, "request.json");
    assert_eq!(declined.status.code(), Some(4));
    assert_eq!(second.status.code(), Some(3));
    assert_eq!(second_filed["adopt"], first_filed["adopt"]);
    assert_ne!(second_filed["ask"], first_filed["ask"]);
}

/// After a write that failed and changed nothing, a plain rerun reads the
/// saved failure, so only `--retry` can ask the user again. It must reach
/// the approval program with the bytes of the first ask.
#[test]
fn rules_import_retry_asks_again_after_failure() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);
    set_request_answer(&test_tools, 5, "");
    let failed = run_hub_rules(&test_tools, &folder, &["import"]);
    let first_filed = read_filed(&folder);

    let plain = run_hub_rules(&test_tools, &folder, &["import"]);
    let plain_args = fs::read_to_string(folder.join("args.txt")).unwrap();
    let retried = run_hub_rules(&test_tools, &folder, &["import", "--retry"]);

    assert_eq!(failed.status.code(), Some(5));
    assert!(
        read_stderr(&failed)
            .trim_end()
            .ends_with("To ask again, run this command with --retry.")
    );
    assert_eq!(plain.status.code(), Some(5));
    assert_eq!(plain_args, "hub-rules adopt-rules\n");
    assert_eq!(retried.status.code(), Some(5));
    assert_eq!(read_filed(&folder), first_filed);
    assert_eq!(
        fs::read_to_string(folder.join("args.txt")).unwrap(),
        "--retry hub-rules adopt-rules\n"
    );
}

/// A write fails when a rule the user approved has left `rules.md`. The
/// agent must read which rule and that no approval was recorded, and the ask
/// must be forgotten, or every later import would read this failure again.
#[test]
fn rules_import_forgets_ask_whose_rule_left() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE, WEEK_RULE]);
    run_hub_rules(&test_tools, &folder, &["import"]);
    let first_filed = read_filed(&folder);
    write_rules(&folder, &[WEEK_RULE]);
    set_request_answer(
        &test_tools,
        5,
        "rules.md changed since the request; ask again",
    );

    let failed = run_hub_rules(&test_tools, &folder, &["import"]);
    clear_request_answer(&test_tools);
    let next = run_hub_rules(&test_tools, &folder, &["import"]);

    assert_eq!(failed.status.code(), Some(5));
    assert_eq!(
        read_stderr(&failed),
        "hub: the user said yes, but the rule 'keep app logs for a day' is no longer in \
         rules.md, so no approval was recorded. Run hub rules import again without \
         --retry, which asks about the rules that rules.md holds now.\n"
    );
    assert_eq!(next.status.code(), Some(3));
    assert_ne!(read_filed(&folder), first_filed);
    assert_eq!(
        read_saved_json(&folder, "prepared.json")["payload"]["lines"]["adopt"],
        json!([WEEK_RULE])
    );
}

/// Tells whether text names a command that `import` and `add` replaced. An
/// agent must never be sent to a command that no longer exists.
fn names_replaced_command(text: &str) -> bool {
    ["propose", "adopt", "carry"]
        .iter()
        .any(|word| text.contains(word))
}

/// The user approves what the card shows, so import must ask nothing about a
/// rule or a run folder that a card cannot show whole, and must write in no
/// folder that is not the hub's. Each refusal must end with a next step the
/// agent can take with `hub rules` commands alone.
#[test]
fn rules_import_refuses_what_prepare_refuses() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let accent = make_home_hub_folder(&test_tools, "accent");
    write_rules(&accent, &[DAY_RULE, "- caf\u{e9} stays open"]);
    let spaced = make_home_hub_folder(&test_tools, "spaced");
    write_rules(&spaced, &["- keep app logs "]);
    let long_folder = make_home_hub_folder(&test_tools, "a-name-of-over-28-characters");
    let elsewhere = make_folder(&test_tools, "elsewhere");
    let link = accent.with_file_name("herdr-hub.link");
    symlink(&elsewhere, &link).unwrap();
    let linked_file = make_home_hub_folder(&test_tools, "linked-file");
    symlink(elsewhere.join("rules.md"), linked_file.join("rules.md")).unwrap();
    let linked_asks = make_home_hub_folder(&test_tools, "linked-asks");
    symlink(
        elsewhere.join("asks.json"),
        linked_asks.join("rules-waiting.json"),
    )
    .unwrap();
    let run_again = "Then run this command again.";
    let ask_user = "Ask the user to correct the line in rules.md by hand. Then run this \
                    command again.";
    let cases: [(&Path, &str, &str); 6] = [
        (&accent, "holds U+00E9", ask_user),
        (&spaced, "ends in a space", ask_user),
        (
            &link,
            "is no hub run folder",
            "Name the hub's run folder with --run.",
        ),
        (&long_folder, "38 characters long", "shorter name."),
        (&linked_file, "rules.md in", run_again),
        (&linked_asks, "rules-waiting.json in", run_again),
    ];

    for (run, reason, next_step) in cases {
        let output = run_hub_rules(&test_tools, run, &["import"]);

        let case_name = format!("{run:?}");
        let stderr = read_stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{case_name}");
        assert!(stderr.starts_with("hub: "), "{case_name}: {stderr}");
        assert!(stderr.contains(reason), "{case_name}: {stderr}");
        assert!(
            stderr.trim_end().ends_with(next_step),
            "{case_name}: {stderr}"
        );
        assert!(!names_approval_program(&stderr), "{case_name}: {stderr}");
        assert!(!names_replaced_command(&stderr), "{case_name}: {stderr}");
        assert!(!run.join("args.txt").exists(), "{case_name}");
        assert!(!elsewhere.join("asks.json").exists(), "{case_name}");
    }
}

/// Runs `hub rules import RUN` on 2026-12-02, with the run folder at `old`
/// as RUN and the one at `new` as the hub's own. Hubs make their run folders
/// in the test's folder.
fn copy_rules(test_tools: &TestTools, old: &Path, new: &Path) -> Result<Vec<String>, HubError> {
    let new = RunFolder::open(new)?;
    copy_approved_rules(&test_tools.tools(), old, &new, date(2026, 12, 2))
        .map(|outcome| outcome.lines)
}

/// The next hub follows the copied rules without asking the user. So
/// `import RUN` must copy only live rules the user approved, record the
/// folder each approval came from, and say why it left the others out. RUN
/// must name the folder it reads, or it would write this run's rules into
/// the old one.
#[test]
fn rules_import_copies_only_approved_live_rules() {
    let test_tools = TestTools::new();
    let new = make_home_hub_folder(&test_tools, "new");
    let old = make_home_hub_folder(&test_tools, "old");
    let night_rule = "- app may restart at night";
    // The built `hub` reads the real clock, so the end is long past.
    let ended_rule = "- demo tracker stays read-only (until: 2000-01-01)";
    approve_proposal(
        &old,
        "add-rules",
        json!({"add": [DAY_RULE, night_rule, ended_rule]}),
    );
    write_rules(&old, &[DAY_RULE, night_rule, ended_rule, HAND_RULE]);

    let output = run_hub_rules(&test_tools, &new, &["import", old.to_str().unwrap()]);

    assert_eq!(
        read_stdout(&output),
        "copied 2 approved live rules from herdr-hub.old/rules.md; the user was not asked\n\
         left out 1 rules that the user did not approve there. To keep one, run hub rules \
         add with its text, which asks the user.\n\
         left out 1 rules that ended\n"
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

/// The new hub may already have rules of its own. `import RUN` must keep
/// them, and add only the lines and approvals this run lacks.
#[test]
fn rules_import_keeps_rules_of_this_run() {
    let test_tools = TestTools::new();
    let new = make_hub_folder(&test_tools, "new");
    approve_proposal(&new, "add-rules", json!({"add": [WEEK_RULE]}));
    // This run's `rules.md` already holds `DAY_RULE` without its hash, and
    // the file's last line has no newline.
    fs::write(new.join("rules.md"), format!("{WEEK_RULE}\n{DAY_RULE}")).unwrap();
    let old = make_hub_folder(&test_tools, "old");
    let night_rule = "- app may restart at night";
    approve_proposal(
        &old,
        "add-rules",
        json!({"add": [WEEK_RULE, DAY_RULE, night_rule]}),
    );

    let lines = copy_rules(&test_tools, &old, &new).unwrap();

    assert_eq!(
        lines,
        [
            "copied 2 approved live rules from herdr-hub.old/rules.md; the user was not asked",
            "left out 1 rules that this run holds with an approval already",
        ]
    );
    assert_eq!(
        fs::read_to_string(new.join("rules.md")).unwrap(),
        format!("{WEEK_RULE}\n{DAY_RULE}\n{night_rule}\n")
    );
    let approved = read_approved(&new);
    assert_eq!(approved["lines"].as_object().unwrap().len(), 3);
}

/// `import RUN` locks the old folder and this run's. Without the refusal, a
/// RUN that names this run's folder would wait on its own lock and never
/// return. A link to the run folder names it too.
#[test]
fn rules_import_refuses_own_run_folder() {
    let test_tools = TestTools::new();
    let folder = make_hub_folder(&test_tools, "rules");
    let link = folder.with_file_name("herdr-hub.link");
    symlink(&folder, &link).unwrap();

    for old in [&folder, &link] {
        let result = copy_rules(&test_tools, old, &folder);

        let Err(HubError::Usage(reason)) = result else {
            panic!("{old:?} was not refused");
        };
        assert!(
            reason.ends_with("leave RUN out to ask the user to approve this run's rules."),
            "{old:?}: {reason}"
        );
    }
}

/// `import RUN` writes rules with no yes from the user. So it must write
/// only where an approved change could, and read approvals only from such a
/// folder. In any other folder it must copy nothing and name the next step.
#[test]
fn rules_import_refuses_folders_approval_refuses() {
    let test_tools = TestTools::new();
    let old = make_hub_folder(&test_tools, "old");
    approve_proposal(&old, "add-rules", json!({"add": [DAY_RULE]}));
    let new = make_hub_folder(&test_tools, "new");
    let no_hub = make_folder(&test_tools, "elsewhere");
    let missing = test_tools.path().join("herdr-hub.missing");
    let long_name = make_hub_folder(&test_tools, "a-name-of-over-28-characters");
    let linked = make_hub_folder(&test_tools, "linked");
    symlink(no_hub.join("rules.md"), linked.join("rules.md")).unwrap();
    let name_old = "Name an old hub's run folder after hub rules import.";
    let run_again = "Then run this command again.";
    let cases = [
        (&no_hub, &new, name_old),
        (&missing, &new, name_old),
        (&old, &no_hub, "Name the hub's run folder with --run."),
        (&old, &long_name, "Give the run folder a shorter name."),
        (&long_name, &new, "Give the run folder a shorter name."),
        (&old, &linked, run_again),
        (&linked, &new, run_again),
    ];

    for (from, to, next_step) in cases {
        let result = copy_rules(&test_tools, from, to);

        let case_name = format!("{from:?} to {to:?}");
        let Err(HubError::Usage(reason)) = result else {
            panic!("{case_name} was not refused");
        };
        assert!(reason.ends_with(next_step), "{case_name}: {reason}");
        assert!(!names_replaced_command(&reason), "{case_name}: {reason}");
        assert!(!to.join("rules-approved.json").exists(), "{case_name}");
        assert!(!no_hub.join("rules.md").exists(), "{case_name}");
    }
}

/// `hub approval` records no hash for a line a card cannot show, so such a
/// hash was never the user's yes to that line. `import RUN` must leave that
/// one rule behind and name it, or the next hub would follow a rule nobody
/// approved. A heading and a second copy of a rule stay behind too, and the
/// rest must still be copied.
#[test]
fn rules_import_names_lines_it_leaves_out() {
    let test_tools = TestTools::new();
    let old = make_hub_folder(&test_tools, "old");
    let new = make_hub_folder(&test_tools, "new");
    approve_proposal(&old, "add-rules", json!({"add": [DAY_RULE]}));
    // The hash file gives the tabbed line the approval of `DAY_RULE`.
    let tabbed_rule = "- keep\tapp logs";
    let tabbed_hash = "7c236d8f246aa0a0fd74e1d91cdb8b0858515a98b67a7ff47402792118f733ff";
    let mut approved = read_approved(&old);
    approved["lines"][tabbed_hash] = approved["lines"][DAY_HASH].clone();
    fs::write(old.join("rules-approved.json"), approved.to_string()).unwrap();
    write_rules(&old, &["# Rules", tabbed_rule, DAY_RULE, DAY_RULE]);

    let lines = copy_rules(&test_tools, &old, &new).unwrap();

    assert_eq!(
        lines,
        [
            "copied 1 approved live rules from herdr-hub.old/rules.md; the user was not asked",
            "left out 1 lines that repeat a rule above them",
            "left out 1 lines that are no rules, such as a heading",
            "left out '- keep<U+0009>app logs', which a card cannot show, since it holds a \
             character outside plain ASCII or ends in a space. Ask the user to correct the \
             line in herdr-hub.old/rules.md by hand. Then run this command again.",
        ]
    );
    assert_eq!(
        fs::read_to_string(new.join("rules.md")).unwrap(),
        format!("{DAY_RULE}\n")
    );
}

/// The line `hub rules import RUN` prints for a rule this run's archive holds.
const LEFT_OUT_TAKEN_OUT: &str = "left out 1 rules that rules-archive.md of this run holds, \
     since they ended here or the user changed them here. To bring one back, run hub \
     rules add with its text, which asks the user.";

/// The old run's approval is the only reason `import RUN` copies with no
/// ask. Once this run's user ended the rule, or changed it to other words,
/// that later answer wins. A second import must leave the rule out, count it
/// and send the agent to `hub rules add`, or it would undo the user's yes.
#[test]
fn rules_import_leaves_out_rules_taken_out() {
    let cases = [
        ("ended", "end-rules", json!({"remove": [DAY_RULE]}), ""),
        (
            "changed",
            "change-rules",
            json!({"remove": [DAY_RULE], "add": [WEEK_RULE]}),
            "- keep app logs for a week\n",
        ),
    ];

    for (case_name, action, change, rules_after) in cases {
        let test_tools = TestTools::new();
        let old = make_hub_folder(&test_tools, "old");
        approve_proposal(&old, "add-rules", json!({"add": [DAY_RULE]}));
        let new = make_hub_folder(&test_tools, "new");
        copy_rules(&test_tools, &old, &new).unwrap();
        approve_proposal(&new, action, change);

        let lines = copy_rules(&test_tools, &old, &new).unwrap();

        assert_eq!(
            lines,
            [
                "copied 0 approved live rules from herdr-hub.old/rules.md; the user was not asked",
                LEFT_OUT_TAKEN_OUT,
            ],
            "{case_name}"
        );
        assert_eq!(
            fs::read_to_string(new.join("rules.md")).unwrap(),
            rules_after,
            "{case_name}"
        );
        assert_eq!(
            read_approved(&new)["lines"].get(DAY_HASH),
            None,
            "{case_name}"
        );
    }
}

/// After the user ended a rule here, an agent can write the same line back
/// into `rules.md` by hand. `import RUN` must give that line no approval, or
/// a rule the user ended would count as approved with no ask.
#[test]
fn rules_import_approves_no_rule_ended_here() {
    let test_tools = TestTools::new();
    let old = make_hub_folder(&test_tools, "old");
    approve_proposal(&old, "add-rules", json!({"add": [DAY_RULE]}));
    let new = make_hub_folder(&test_tools, "new");
    approve_proposal(&new, "add-rules", json!({"add": [DAY_RULE]}));
    approve_proposal(&new, "end-rules", json!({"remove": [DAY_RULE]}));
    write_rules(&new, &[DAY_RULE]);

    let lines = copy_rules(&test_tools, &old, &new).unwrap();

    assert_eq!(lines[1], LEFT_OUT_TAKEN_OUT);
    assert_eq!(read_approved(&new)["lines"].get(DAY_HASH), None);
}

/// A rule the user ended here and then approved again with `hub rules add`
/// is live by the user's last answer. `import RUN` must report it as held,
/// not send the agent to add a rule that is already there.
#[test]
fn rules_import_holds_rule_approved_again() {
    let test_tools = TestTools::new();
    let old = make_hub_folder(&test_tools, "old");
    approve_proposal(&old, "add-rules", json!({"add": [DAY_RULE]}));
    let new = make_hub_folder(&test_tools, "new");
    approve_proposal(&new, "add-rules", json!({"add": [DAY_RULE]}));
    approve_proposal(&new, "end-rules", json!({"remove": [DAY_RULE]}));
    approve_proposal(&new, "add-rules", json!({"add": [DAY_RULE]}));

    let lines = copy_rules(&test_tools, &old, &new).unwrap();

    assert_eq!(
        lines,
        [
            "copied 0 approved live rules from herdr-hub.old/rules.md; the user was not asked",
            "left out 1 rules that this run holds with an approval already",
        ]
    );
}

/// Both forms of import ask or copy by what `rules-approved.json` says. For
/// a file that does not parse, the agent must read which folder holds it
/// and a step it can take, not only the parser's reason.
#[test]
fn rules_import_names_step_for_damaged_approvals() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let damaged = make_home_hub_folder(&test_tools, "damaged");
    write_rules(&damaged, &[DAY_RULE]);
    fs::write(damaged.join("rules-approved.json"), "not json").unwrap();
    let new = make_home_hub_folder(&test_tools, "new");
    let cases: [(&Path, &[&str]); 2] = [
        (&damaged, &["import"]),
        (&new, &["import", damaged.to_str().unwrap()]),
    ];

    for (run, args) in cases {
        let output = run_hub_rules(&test_tools, run, args);

        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(
            read_stderr(&output),
            "hub: rules-approved.json in herdr-hub.damaged is damaged, so hub cannot tell \
             which rules the user approved there. Nothing was asked and nothing was \
             copied. Ask the user to repair that file by hand, or to delete it, which \
             leaves every rule of that folder with no approval. Then run this command \
             again.\n",
            "{args:?}"
        );
        assert!(!run.join("args.txt").exists(), "{args:?}");
        assert!(!new.join("rules.md").exists(), "{args:?}");
    }
}

/// `--retry` asks the user again, and `import RUN` asks nothing. The two
/// together must copy nothing and say to leave `--retry` out, or an agent
/// that retries a failed ask by habit would copy rules without meaning to.
#[test]
fn rules_import_refuses_retry_with_a_folder() {
    let test_tools = TestTools::new();
    let old = make_home_hub_folder(&test_tools, "old");
    approve_proposal(&old, "add-rules", json!({"add": [DAY_RULE]}));
    let new = make_home_hub_folder(&test_tools, "new");

    let output = run_hub_rules(
        &test_tools,
        &new,
        &["import", old.to_str().unwrap(), "--retry"],
    );

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        read_stderr(&output),
        "hub: hub rules import RUN asks the user nothing, so --retry has nothing to ask \
         again, and nothing was copied. Run this command again without --retry.\n"
    );
    assert!(!new.join("rules.md").exists());
}

/// `--retry` only asks again about an ask whose write failed. With no such
/// ask, `import --retry` must ask the user nothing and name the plain
/// command, or `--retry` would become a second way to file a new ask.
#[test]
fn rules_import_retry_needs_an_earlier_ask() {
    let test_tools = TestTools::new();
    write_fake_request(&test_tools);
    let folder = make_rules_folder(&test_tools, &[DAY_RULE]);

    let output = run_hub_rules(&test_tools, &folder, &["import", "--retry"]);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        read_stderr(&output),
        "hub: this command has no earlier ask to ask again, and --retry only asks again \
         after exit 5. Run hub rules import without --retry, which asks anew about each \
         rule that has no approval now.\n"
    );
    assert!(!folder.join("args.txt").exists());
}
