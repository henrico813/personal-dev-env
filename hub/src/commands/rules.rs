//! Runs `hub rules`, which prints the live rules of `rules.md`, and `hub rules
//! prune`, which archives ended rules. A rule is a `- ` line. A tag at its
//! end, such as `(until: 2026-12-01)`, says when it ends, and a rule with no
//! tag stays live.
//!
//! This module also runs `hub approval`, which writes a change to
//! `rules.md` for `request`, a program in this repository's `pdev`
//! folder. `request` asks the user about the change. It runs the
//! command once to check the change and, after the user's yes, once more to
//! write it. The command itself does not check for that yes.
//! `rules-approved.json` holds the SHA-256 hash of each line the user
//! approved.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::LazyLock;

use jiff::civil::Date;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::Outcome;
use crate::external::cards::{CardKey, ListedCard, Stage};
use crate::shared::run_folder::{RunFolder, take_file_lock, write_file_whole};
use crate::shared::{HubError, Tools};

/// Past this many live rules, `hub handoff` warns, since every new hub
/// reads them all.
pub(crate) const LIVE_RULE_LIMIT: usize = 40;

/// Prune and each approved change hold this lock from their read of
/// `rules.md` to their last write, so neither undoes the other.
const RULES_LOCK: &str = "rules.md.lock";
/// Holds each approved line's hash, with the request and day of its approval.
const APPROVED_LINES_FILE: &str = "rules-approved.json";

/// The end tag at the end of a rule, such as `(until: never)`.
static END_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(until: ([^()]+)\)\s*$").unwrap());
/// A pull request end, such as `pr owner/name#39 merged`.
static PR_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^pr ([\w.-]+/[\w.-]+)#([0-9]+) merged$").unwrap());
/// A card end, such as `card DEMO-KB-007 done`.
static CARD_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^card (\S+) done$").unwrap());

/// The lines of `rules.md` once each rule's end is checked.
#[derive(Default)]
pub(crate) struct SortedRules {
    /// Every line but the ended rules, in file order.
    pub(crate) kept: Vec<String>,
    pub(crate) ended: Vec<String>,
    /// How many kept lines are rules.
    pub(crate) live_count: usize,
    /// One line per rule whose end could not be checked. Each such
    /// rule stays live, so a failed check never hides a rule.
    pub(crate) warnings: Vec<String>,
}

/// The action word an agent passes to `request`, such as `add-rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApprovalAction {
    Add,
    Change,
    /// Moves the lines to `rules-archive.md`, as prune does.
    End,
    /// Records the hashes of lines already in `rules.md` and writes no line.
    Adopt,
}

impl ApprovalAction {
    /// Returns the action word as the agent wrote it, such as `end-rules`.
    fn as_str(self) -> &'static str {
        match self {
            ApprovalAction::Add => "add-rules",
            ApprovalAction::Change => "change-rules",
            ApprovalAction::End => "end-rules",
            ApprovalAction::Adopt => "adopt-rules",
        }
    }
}

impl FromStr for ApprovalAction {
    type Err = String;

    fn from_str(name: &str) -> Result<ApprovalAction, String> {
        [
            ApprovalAction::Add,
            ApprovalAction::Change,
            ApprovalAction::End,
            ApprovalAction::Adopt,
        ]
        .into_iter()
        .find(|action| action.as_str() == name)
        .ok_or_else(|| format!("unknown action {name}"))
    }
}

/// Which half of an approval `request` wants. Prepare comes before
/// it asks the user, and run comes after the user's yes.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum AdapterStep {
    Prepare,
    Run,
}

/// The lines of one change, as the agent's request file gives them. Hub
/// compares and writes each line byte for byte.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RulesPayload {
    add: Vec<String>,
    /// Lines to take out of `rules.md`. Prepare refuses the change when one
    /// is missing, and run fails without writing.
    remove: Vec<String>,
    /// Lines in `rules.md` to record as approved.
    adopt: Vec<String>,
}

/// The contents of `rules-approved.json`. `lines` maps each approved line's
/// SHA-256 hash to its approval.
#[derive(Serialize, Deserialize)]
struct ApprovedLines {
    version: u32,
    lines: BTreeMap<String, ApprovedLine>,
}

/// The ID of the request in which the user approved a line, and the day of
/// that approval.
#[derive(Clone, Serialize, Deserialize)]
struct ApprovedLine {
    request: String,
    approved: Date,
}

/// One call from `request`, as JSON on standard input.
#[derive(Deserialize)]
struct AdapterCall {
    protocol: u32,
    action: String,
    /// The folder `request` ran in, which `hub approval`
    /// opens as the run folder.
    directory: PathBuf,
    /// The JSON of the file the agent passed to `request`, sent to
    /// prepare. A key the file holds twice is kept once here, so prepare
    /// reads the lines from the call's text, as `PrepareInput` says.
    #[serde(default)]
    input: Value,
    #[serde(default)]
    request_id: String,
    /// The payload prepare returned, sent to run.
    #[serde(default)]
    payload: Value,
}

/// The agent's file inside a prepare call. Prepare reads it from the call's
/// text, where serde refuses a key written twice. A parsed `Value` would
/// keep the last copy without a word, and the agent could not tell which
/// lines the user was shown.
#[derive(Deserialize)]
struct PrepareInput {
    input: RulesPayload,
}

/// Why a run failed, where `unchanged` means it changed no file.
struct RunFailure {
    reason: String,
    unchanged: bool,
}

/// Prints the kept lines of `rules.md`, a count line, then a warning
/// per rule it could not check. With `prune`, it moves the ended
/// rules to `rules-archive.md`, drops their hashes from
/// `rules-approved.json`, and prints how many it moved, then the warnings.
pub fn run_rules(
    tools: &Tools<'_>,
    run: &RunFolder,
    today: Date,
    prune: bool,
) -> Result<Outcome, HubError> {
    let _lock = prune
        .then(|| take_file_lock(&run.path().join(RULES_LOCK)))
        .transpose()?;
    let text = run.read_optional_file("rules.md")?;
    let sorted = sort_rules(&text, tools, today);
    let mut lines = Vec::new();
    if prune {
        if !sorted.ended.is_empty() {
            // A damaged hash file stops prune here, before any rule moves.
            let approved = read_approved_lines(run)?;
            move_ended_rules(run, &sorted)?;
            drop_approved_hashes(run, approved, &sorted.ended)?;
        }
        lines.push(format!(
            "moved {} ended rules to rules-archive.md; {} live rules left",
            sorted.ended.len(),
            sorted.live_count
        ));
    } else {
        lines.extend(sorted.kept.iter().cloned());
        lines.push(format!(
            "{} live rules, {} ended",
            sorted.live_count,
            sorted.ended.len()
        ));
    }
    lines.extend(sorted.warnings);
    Ok(Outcome { lines })
}

/// Answers one JSON call from `request` with one JSON line. Prepare
/// checks a proposed change and builds the approval card, the summary the
/// user reads before answering. Run writes the change after the user's yes.
///
/// # Errors
/// Returns an error only when the call does not parse or its protocol is
/// not 1. A refusal or a failed run is an `Ok` reply whose JSON holds
/// `refused` or an `exit` of 1. After an error on the run step,
/// `request` treats the change as possibly made.
pub fn run_approval_adapter(
    step: AdapterStep,
    call_text: &str,
    today: Date,
) -> Result<Outcome, HubError> {
    let call: AdapterCall = serde_json::from_str(call_text)
        .map_err(|error| HubError::Usage(format!("not an adapter call, {error}")))?;
    if call.protocol != 1 {
        return Err(HubError::Usage(format!(
            "adapter protocol {} is not 1",
            call.protocol
        )));
    }
    let mut reply = match step {
        AdapterStep::Prepare => {
            prepare_rule_change(call, call_text).unwrap_or_else(|reason| json!({"refused": reason}))
        }
        AdapterStep::Run => match write_approved_change(call, today) {
            Ok(output) => json!({"exit": 0, "output": output, "unchanged": false}),
            Err(failure) => json!({
                "exit": 1,
                "output": failure.reason,
                "unchanged": failure.unchanged,
            }),
        },
    };
    reply["protocol"] = Value::from(1);
    Ok(Outcome::from_line(reply.to_string()))
}

/// Checks a proposal against `rules.md` and returns the payload and the
/// approval card. It only reads files. Each `Err` holds the refusal text
/// that `request` prints.
///
/// The card and the payload both come from the lines read here, and run
/// writes only that payload. So the user approves the lines that run
/// writes, whatever else the agent's file holds.
fn prepare_rule_change(call: AdapterCall, call_text: &str) -> Result<Value, String> {
    let action: ApprovalAction = call.action.parse()?;
    // Serde reads a list as a struct's fields in order, which the file
    // format does not allow.
    if !call.input.is_object() {
        return Err("the request file does not hold one JSON object".to_owned());
    }
    let PrepareInput { input: payload } =
        serde_json::from_str(call_text).map_err(|error| describe_input_error(&error))?;
    check_payload_shape(action, &payload)?;
    check_line_forms(&payload)?;
    let run = RunFolder::open(&call.directory).map_err(|error| error.to_string())?;
    let text = run
        .read_optional_file("rules.md")
        .map_err(|error| error.to_string())?;
    let has_line = |line: &&String| text.lines().any(|kept| kept == *line);
    let mut old_lines = payload.remove.iter().chain(&payload.adopt);
    if let Some(line) = old_lines.find(|line| !has_line(line)) {
        return Err(format!("'{line}' is not in rules.md"));
    }
    if let Some(line) = payload.add.iter().find(has_line) {
        return Err(format!("'{line}' is already in rules.md"));
    }
    let card = build_approval_card(action, &payload, run.path());
    Ok(json!({"payload": payload, "card": card}))
}

/// Returns serde's reason without its line and column, which count in the
/// adapter call and not in the agent's file.
fn describe_input_error(error: &serde_json::Error) -> String {
    let reason = error.to_string();
    match reason.rfind(" at line ") {
        Some(end) => reason[..end].to_owned(),
        None => reason,
    }
}

/// Refuses a payload whose kinds of lines do not match its action.
fn check_payload_shape(action: ApprovalAction, payload: &RulesPayload) -> Result<(), String> {
    let adds = !payload.add.is_empty();
    let removes = !payload.remove.is_empty();
    let adopts = !payload.adopt.is_empty();
    let (fits, kinds) = match action {
        ApprovalAction::Add => (adds && !removes && !adopts, "add lines only"),
        ApprovalAction::Change => (adds && removes && !adopts, "remove and add lines"),
        ApprovalAction::End => (!adds && removes && !adopts, "remove lines only"),
        ApprovalAction::Adopt => (!adds && !removes && adopts, "adopt lines only"),
    };
    if fits {
        Ok(())
    } else {
        Err(format!("{} takes {kinds}", action.as_str()))
    }
}

/// Refuses lines that `rules.md` could not hold as the card shows them. A
/// line with a line break is written as two lines, an add line without
/// `- ` is no rule, and a line listed twice is written or archived twice.
fn check_line_forms(payload: &RulesPayload) -> Result<(), String> {
    let every_line: Vec<&String> = payload
        .add
        .iter()
        .chain(&payload.remove)
        .chain(&payload.adopt)
        .collect();
    if let Some(line) = every_line.iter().find(|line| line.contains(['\n', '\r'])) {
        return Err(format!("{line:?} holds a line break"));
    }
    if let Some(line) = payload.add.iter().find(|line| !line.starts_with("- ")) {
        return Err(format!(
            "'{line}' does not start with '- ', so it is not a rule"
        ));
    }
    let mut seen = BTreeSet::new();
    if let Some(line) = every_line.iter().find(|line| !seen.insert(line.as_str())) {
        return Err(format!("'{line}' is listed twice"));
    }
    Ok(())
}

/// Builds the approval card, with the change as a diff. An adopt line gets
/// two spaces where a changed line has `-` or `+`, since `rules.md` keeps the
/// line as it is.
///
/// The phone question shows the card's action and subject, and not the
/// diff. A one-line change has its line as the subject and `ask` as its
/// `phone` value, so the question holds the whole change. A longer change
/// has a count as the subject and `notice` as its `phone` value.
/// `request` then sends nothing to the phone, and the user answers
/// in the Herdr popup or a terminal.
///
/// `request` files a change for the folder the agent ran it in. The card
/// names that folder, so the user sees which hub's rules change. Its
/// `where` holds the folder's name and its `full` text the whole path.
fn build_approval_card(action: ApprovalAction, payload: &RulesPayload, folder: &Path) -> Value {
    let marked: Vec<(&str, &String)> = payload
        .remove
        .iter()
        .map(|line| ("-", line))
        .chain(payload.add.iter().map(|line| ("+", line)))
        .chain(payload.adopt.iter().map(|line| ("  ", line)))
        .collect();
    let diff: Vec<String> = marked
        .iter()
        .map(|(mark, line)| format!("{mark}{line}"))
        .collect();
    let diff = diff.join("\n");
    let (subject, phone) = match marked.as_slice() {
        [(_, line)] => (line.to_string(), "ask"),
        _ if action == ApprovalAction::Add => (format!("{} new lines", marked.len()), "notice"),
        _ => (format!("{} lines", marked.len()), "notice"),
    };
    let folder_name = folder
        .file_name()
        .map_or_else(|| folder.to_string_lossy(), |name| name.to_string_lossy());
    json!({
        "tool": "Hub",
        "action": action.as_str().replace('-', " "),
        "target": "",
        "where": format!("{folder_name}/rules.md"),
        "subject": subject,
        "preview": {"text": diff},
        "full": format!("rules.md in {}\n{diff}", folder.display()),
        "risk": "normal",
        "phone": phone,
    })
}

/// Writes an approved change if `rules.md` still holds each remove and adopt
/// line, and no add line. It first refuses a payload that prepare would
/// refuse, so it writes nothing a card could not have shown. A failure that may have left a file changed sets
/// `unchanged` to false, so `request` keeps the request for a check
/// by hand.
fn write_approved_change(call: AdapterCall, today: Date) -> Result<String, RunFailure> {
    let action: ApprovalAction = call.action.parse().map_err(fail_unchanged)?;
    let payload: RulesPayload = serde_json::from_value(call.payload).map_err(fail_unchanged)?;
    check_payload_shape(action, &payload).map_err(fail_unchanged)?;
    check_line_forms(&payload).map_err(fail_unchanged)?;
    let run = RunFolder::open(&call.directory).map_err(fail_unchanged)?;
    let _lock = take_file_lock(&run.path().join(RULES_LOCK)).map_err(fail_unchanged)?;
    let text = run.read_optional_file("rules.md").map_err(fail_unchanged)?;
    let mut approved = read_approved_lines(&run).map_err(fail_unchanged)?;
    let has_line = |line: &String| text.lines().any(|kept| kept == line);
    let old_lines_kept = payload.remove.iter().chain(&payload.adopt).all(has_line);
    let new_line_present = payload.add.iter().any(has_line);
    if !old_lines_kept || new_line_present {
        return Err(fail_unchanged(
            "rules.md changed since the request; ask again",
        ));
    }
    // The writes run in this order, archive, then `rules.md`, then the hash
    // file. Each failure reports as unchanged only when no earlier write ran.
    let archive_untouched = action != ApprovalAction::End;
    let rules_file_untouched = action == ApprovalAction::Adopt;
    if action == ApprovalAction::End {
        append_to_archive(&run, &payload.remove).map_err(|error| RunFailure {
            reason: error.to_string(),
            unchanged: false,
        })?;
    }
    if action != ApprovalAction::Adopt {
        let kept = text
            .lines()
            .filter(|line| !payload.remove.iter().any(|old| old == line));
        let new_text: String = kept
            .chain(payload.add.iter().map(String::as_str))
            .map(|line| format!("{line}\n"))
            .collect();
        write_file_whole(&run.path().join("rules.md"), &new_text).map_err(|error| RunFailure {
            reason: error.to_string(),
            unchanged: archive_untouched,
        })?;
    }
    for line in &payload.remove {
        approved.lines.remove(&hash_line(line));
    }
    let approval = ApprovedLine {
        request: call.request_id,
        approved: today,
    };
    for line in payload.add.iter().chain(&payload.adopt) {
        approved.lines.insert(hash_line(line), approval.clone());
    }
    write_approved_lines(&run, &approved).map_err(|error| RunFailure {
        reason: error.to_string(),
        unchanged: rules_file_untouched,
    })?;
    Ok(format!(
        "approved; added {}, removed {} and adopted {} lines in rules.md",
        payload.add.len(),
        payload.remove.len(),
        payload.adopt.len()
    ))
}

/// Returns a run failure that changed no file.
fn fail_unchanged(reason: impl Display) -> RunFailure {
    RunFailure {
        reason: reason.to_string(),
        unchanged: true,
    }
}

/// Reads `rules-approved.json`. A missing file reads as no approved lines.
fn read_approved_lines(run: &RunFolder) -> Result<ApprovedLines, HubError> {
    let Some(text) = run.read_file_if_exists(APPROVED_LINES_FILE)? else {
        return Ok(ApprovedLines {
            version: 1,
            lines: BTreeMap::new(),
        });
    };
    serde_json::from_str(&text).map_err(|error| HubError::File {
        path: run.path().join(APPROVED_LINES_FILE),
        source: error.into(),
    })
}

/// Replaces `rules-approved.json` whole, so a reader never sees half of it.
fn write_approved_lines(run: &RunFolder, approved: &ApprovedLines) -> Result<(), HubError> {
    let mut text =
        serde_json::to_string_pretty(approved).expect("a map with text keys always serializes");
    text.push('\n');
    write_file_whole(&run.path().join(APPROVED_LINES_FILE), &text)
}

/// Drops each line's hash from the approved lines. It writes
/// `rules-approved.json` only when it removed a hash, so prune never creates
/// the file.
fn drop_approved_hashes(
    run: &RunFolder,
    mut approved: ApprovedLines,
    lines: &[String],
) -> Result<(), HubError> {
    let count_before = approved.lines.len();
    for line in lines {
        approved.lines.remove(&hash_line(line));
    }
    if approved.lines.len() == count_before {
        return Ok(());
    }
    write_approved_lines(run, &approved)
}

/// Returns the SHA-256 of the line's bytes in lowercase hex.
fn hash_line(line: &str) -> String {
    Sha256::digest(line.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Splits `rules.md` text into kept lines and ended rules.
pub(crate) fn sort_rules(text: &str, tools: &Tools<'_>, today: Date) -> SortedRules {
    let mut sorted = SortedRules::default();
    // `card list` runs at most once, on the first rule that names a card.
    let mut card_list = None;
    for line in text.lines() {
        let is_rule = line.starts_with("- ");
        let end = is_rule
            .then(|| END_TAG.captures(line))
            .flatten()
            .map(|found| found[1].trim().to_owned());
        let ended = match end {
            None => false,
            Some(end) => match has_rule_ended(&end, tools, today, &mut card_list) {
                Ok(ended) => ended,
                Err(reason) => {
                    sorted.warnings.push(format!("unchecked, {reason}: {line}"));
                    false
                }
            },
        };
        if ended {
            sorted.ended.push(line.to_owned());
        } else {
            sorted.live_count += usize::from(is_rule);
            sorted.kept.push(line.to_owned());
        }
    }
    sorted
}

/// Returns whether the end in a rule's tag has come. A date end keeps
/// the rule live through that day. A card ends when done or dropped.
fn has_rule_ended(
    end: &str,
    tools: &Tools<'_>,
    today: Date,
    card_list: &mut Option<Result<Vec<ListedCard>, String>>,
) -> Result<bool, String> {
    if end == "never" {
        return Ok(false);
    }
    if let Ok(date) = end.parse::<Date>() {
        return Ok(today > date);
    }
    if let Some(found) = PR_END.captures(end) {
        let number = found[2]
            .parse()
            .map_err(|_| format!("{} is not a pull request number", &found[2]))?;
        return tools.pull_requests.is_merged(&found[1], number);
    }
    if let Some(found) = CARD_END.captures(end) {
        let key: CardKey = found[1].parse()?;
        let listed = card_list
            .get_or_insert_with(|| tools.cards.list_cards().map_err(|error| error.to_string()))
            .as_ref()
            .map_err(Clone::clone)?;
        let card = listed
            .iter()
            .find(|card| card.key == key)
            .ok_or_else(|| format!("no card {}", key.as_str()))?;
        return Ok(matches!(card.stage, Stage::Done | Stage::Dropped));
    }
    Err(format!("unknown end '{end}'"))
}

/// Appends the ended rules to `rules-archive.md`, then rewrites
/// `rules.md` without them. In that order, a failure between the two
/// leaves a rule in both files, never in neither.
fn move_ended_rules(run: &RunFolder, sorted: &SortedRules) -> Result<(), HubError> {
    if sorted.ended.is_empty() {
        return Ok(());
    }
    append_to_archive(run, &sorted.ended)?;
    let mut kept = sorted.kept.join("\n");
    kept.push('\n');
    write_file_whole(&run.path().join("rules.md"), &kept)
}

/// Appends the lines to `rules-archive.md`, making it when missing.
fn append_to_archive(run: &RunFolder, lines: &[String]) -> Result<(), HubError> {
    let archive = run.path().join("rules-archive.md");
    let appended = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&archive)
        .and_then(|mut file| lines.iter().try_for_each(|line| writeln!(file, "{line}")));
    appended.map_err(|source| HubError::File {
        path: archive,
        source,
    })
}
