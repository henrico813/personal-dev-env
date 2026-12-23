//! Runs `hub rules`, which prints the live rules of `rules.md`, and `hub rules
//! prune`, which archives ended rules. A rule is any line but a blank line
//! or a `#` heading. Both `- merge without asking` and `--model 'NAME'` are
//! rules. A tag at a rule's end, such as `(until: 2026-12-01)`, says when
//! it ends, and a rule with no tag never ends.
//!
//! This module also runs `hub approval`, which writes a change to
//! `rules.md` for `request`, a program in this repository's `pdev`
//! folder. `request` asks the user about the change. It runs the
//! command once to check the change and, after the user's yes, once more to
//! write it. The command itself does not check for that yes.
//! `rules-approved.json` holds the SHA-256 hash of each line the user
//! approved, so a line with no hash never got the user's yes.
//! `hub rules` counts a line as live only when it has a hash. The one
//! exception is a folder that holds the installer's `rules-adopt-pending`
//! file, where lines without a hash stay live through that file's date.
//!
//! `hub rules propose` and `hub rules adopt` ask the user through
//! `request`, and `hub rules carry` copies approved rules to a new
//! run folder.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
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

/// Prune, carry and each approved change hold this lock from their read
/// of `rules.md` to their last write, so none undoes another.
const RULES_LOCK: &str = "rules.md.lock";
/// Holds each approved line's hash, with the request and day of its approval.
const APPROVED_LINES_FILE: &str = "rules-approved.json";
/// The installer's marker in each hub folder that existed before rules
/// needed the user's yes.
const ADOPT_MARKER_FILE: &str = "rules-adopt-pending";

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
    /// Every line but the ended rules, in file order, unapproved rules
    /// included.
    pub(crate) kept: Vec<String>,
    pub(crate) ended: Vec<String>,
    /// How many kept lines are live rules.
    pub(crate) live_count: usize,
    /// Rule lines whose hash is not in `rules-approved.json`, printed
    /// under "Unapproved" and not live. Empty through the adopt marker's date.
    pub(crate) unapproved: Vec<String>,
    /// Lines printed after the count. A rule whose end could not be
    /// checked gets one and stays live, so a failed check never hides it.
    pub(crate) warnings: Vec<String>,
}

impl SortedRules {
    /// Returns the kept rules that are live, in file order.
    pub(crate) fn list_live_rules(&self) -> impl Iterator<Item = &str> {
        self.kept
            .iter()
            .filter(|line| is_rule_line(line) && !self.unapproved.contains(line))
            .map(String::as_str)
    }
}

/// The action word an agent passes to `request`, such as `add-rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalAction {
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

/// The lines of one change, as the request file gives them. Hub compares
/// and writes each line byte for byte. `hub rules propose` and `hub rules
/// adopt` write that file.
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
    /// The run folder `hub rules carry` copied the line from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<String>,
}

/// The `rules-adopt-pending` file. Through its date, rules without a
/// hash stay live, so an old folder keeps its rules until adopted.
#[derive(Deserialize)]
struct AdoptMarker {
    until: Date,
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
    /// prepare.
    #[serde(default)]
    input: Value,
    #[serde(default)]
    request_id: String,
    /// The payload prepare returned, sent to run.
    #[serde(default)]
    payload: Value,
}

/// Why a run failed, where `unchanged` means it changed no file.
struct RunFailure {
    reason: String,
    unchanged: bool,
}

/// Prints the kept lines of `rules.md` except the unapproved rules. Then
/// it prints "Unapproved" with those rules, a count line and the warnings.
/// With `prune`, it moves the ended rules to `rules-archive.md`, drops their
/// hashes from `rules-approved.json`, and prints how many it moved, then
/// the warnings.
pub fn run_rules(
    tools: &Tools<'_>,
    run: &RunFolder,
    today: Date,
    prune: bool,
) -> Result<Outcome, HubError> {
    let _lock = prune
        .then(|| take_file_lock(&run.path().join(RULES_LOCK)))
        .transpose()?;
    let sorted = read_sorted_rules(run, tools, today)?;
    let mut lines = Vec::new();
    if prune {
        if !sorted.ended.is_empty() {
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
        let lines_before_unapproved = sorted
            .kept
            .iter()
            .filter(|line| !sorted.unapproved.contains(line));
        lines.extend(lines_before_unapproved.cloned());
        if !sorted.unapproved.is_empty() {
            lines.push("Unapproved".to_owned());
            lines.extend(sorted.unapproved.iter().cloned());
        }
        lines.push(format!(
            "{} live rules, {} ended",
            sorted.live_count,
            sorted.ended.len()
        ));
    }
    lines.extend(sorted.warnings);
    Ok(Outcome { lines })
}

/// Sends the lines of `file` to `request hub-rules`, which runs
/// in the run folder. Returns `HubError::Exited` with the code when
/// `request` exits nonzero, such as 3 for no answer yet. A line
/// that starts with `was: ` names a rule to remove, and each other line
/// that is not empty is a new rule. With `retry`, a request for the same
/// lines whose run failed and changed nothing is asked again.
pub fn run_rules_propose(
    request_approval: &Path,
    run: &RunFolder,
    action: ApprovalAction,
    file: &Path,
    retry: bool,
) -> Result<Outcome, HubError> {
    let text = fs::read_to_string(file).map_err(|source| HubError::File {
        path: file.to_owned(),
        source,
    })?;
    let mut payload = RulesPayload::default();
    for line in text.lines().filter(|line| !line.is_empty()) {
        match line.strip_prefix("was: ") {
            Some(old) => payload.remove.push(old.to_owned()),
            None => payload.add.push(line.to_owned()),
        }
    }
    ask_for_approval(request_approval, run, action, &payload, retry)
}

/// Asks the user, through `request` as propose does, to approve
/// each rule line of `rules.md` that has no hash. Ended lines count too.
/// `retry` asks again after a failed run, as in propose.
pub fn run_rules_adopt(
    request_approval: &Path,
    run: &RunFolder,
    retry: bool,
) -> Result<Outcome, HubError> {
    let text = run.read_optional_file("rules.md")?;
    let approved = read_approved_lines(run)?;
    let mut payload = RulesPayload::default();
    for line in text.lines().filter(|line| is_rule_line(line)) {
        let is_unapproved = !approved.lines.contains_key(&hash_line(line));
        if is_unapproved && !payload.adopt.iter().any(|seen| seen == line) {
            payload.adopt.push(line.to_owned());
        }
    }
    if payload.adopt.is_empty() {
        return Ok(Outcome::from_line("nothing to adopt"));
    }
    ask_for_approval(
        request_approval,
        run,
        ApprovalAction::Adopt,
        &payload,
        retry,
    )
}

/// Copies each live rule that has a hash from the old run folder to
/// the new one. Each copied approval gets a `from` field that names
/// the old folder. Carry asks the user nothing, so a rule without a
/// hash stays behind.
pub fn run_rules_carry(
    tools: &Tools<'_>,
    old: &RunFolder,
    new: &RunFolder,
    today: Date,
) -> Result<Outcome, HubError> {
    // Carry would wait forever on its own lock if it locked one folder
    // twice.
    if fs::canonicalize(old.path()).ok() == fs::canonicalize(new.path()).ok() {
        return Err(HubError::Usage(
            "--from names the same folder as --run".to_owned(),
        ));
    }
    let _old_lock = take_file_lock(&old.path().join(RULES_LOCK))?;
    let _new_lock = take_file_lock(&new.path().join(RULES_LOCK))?;
    let sorted = sort_rules(&old.read_optional_file("rules.md")?, tools, today);
    let old_approved = read_approved_lines(old)?;
    let mut new_text = new.read_optional_file("rules.md")?;
    let mut new_approved = read_approved_lines(new)?;
    let from = old.path().display().to_string();
    let (mut carried, mut left_out) = (0, 0);
    for line in sorted.kept.iter().filter(|line| is_rule_line(line)) {
        let hash = hash_line(line);
        let Some(approval) = old_approved.lines.get(&hash) else {
            left_out += 1;
            continue;
        };
        let has_line = new_text.lines().any(|kept| kept == line);
        if has_line && new_approved.lines.contains_key(&hash) {
            continue;
        }
        // The new folder may already hold the line, such as one copied by
        // hand, or only its hash. Add the part it lacks. When the new
        // folder already has the hash, keep its approval entry as it is.
        if !has_line {
            if !new_text.is_empty() && !new_text.ends_with('\n') {
                new_text.push('\n');
            }
            new_text.push_str(&format!("{line}\n"));
        }
        new_approved
            .lines
            .entry(hash)
            .or_insert_with(|| ApprovedLine {
                from: Some(from.clone()),
                ..approval.clone()
            });
        carried += 1;
    }
    if carried > 0 {
        write_file_whole(&new.path().join("rules.md"), &new_text)?;
        write_approved_lines(new, &new_approved)?;
    }
    Ok(Outcome::from_line(format!(
        "carried {carried} approved live rules; left out {left_out} without approval"
    )))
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
    call: &str,
    today: Date,
) -> Result<Outcome, HubError> {
    let call: AdapterCall = serde_json::from_str(call)
        .map_err(|error| HubError::Usage(format!("not an adapter call, {error}")))?;
    if call.protocol != 1 {
        return Err(HubError::Usage(format!(
            "adapter protocol {} is not 1",
            call.protocol
        )));
    }
    let mut reply = match step {
        AdapterStep::Prepare => {
            prepare_rule_change(call).unwrap_or_else(|reason| json!({"refused": reason}))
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
fn prepare_rule_change(call: AdapterCall) -> Result<Value, String> {
    let action: ApprovalAction = call.action.parse()?;
    let payload: RulesPayload =
        serde_json::from_value(call.input).map_err(|error| error.to_string())?;
    check_payload_shape(action, &payload)?;
    let run = RunFolder::open(&call.directory).map_err(|error| error.to_string())?;
    let text = run
        .read_optional_file("rules.md")
        .map_err(|error| error.to_string())?;
    let has_line = |line: &&String| text.lines().any(|kept| kept == *line);
    let mut every_line = payload
        .add
        .iter()
        .chain(&payload.remove)
        .chain(&payload.adopt);
    if let Some(line) = every_line.find(|line| line.contains(['\n', '\r'])) {
        return Err(format!("{line:?} holds a line break"));
    }
    if let Some(line) = payload.add.iter().find(|line| !line.starts_with("- ")) {
        return Err(format!(
            "'{line}' does not start with '- ', which each new rule needs"
        ));
    }
    let mut old_lines = payload.remove.iter().chain(&payload.adopt);
    if let Some(line) = old_lines.find(|line| !has_line(line)) {
        return Err(format!("'{line}' is not in rules.md"));
    }
    if let Some(line) = payload.add.iter().find(has_line) {
        return Err(format!("'{line}' is already in rules.md"));
    }
    let card = build_approval_card(action, &payload);
    Ok(json!({"payload": payload, "card": card}))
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
fn build_approval_card(action: ApprovalAction, payload: &RulesPayload) -> Value {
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
    json!({
        "tool": "Hub",
        "action": action.as_str().replace('-', " "),
        "target": "",
        "where": "rules.md",
        "subject": subject,
        "preview": {"text": diff},
        "full": diff,
        "risk": "normal",
        "phone": phone,
    })
}

/// Writes an approved change if `rules.md` still holds each remove and adopt
/// line, and no add line. A failure that may have left a file changed sets
/// `unchanged` to false, so `request` keeps the request for a check
/// by hand.
fn write_approved_change(call: AdapterCall, today: Date) -> Result<String, RunFailure> {
    let action: ApprovalAction = call.action.parse().map_err(fail_unchanged)?;
    let payload: RulesPayload = serde_json::from_value(call.payload).map_err(fail_unchanged)?;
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
        from: None,
    };
    for line in payload.add.iter().chain(&payload.adopt) {
        approved.lines.insert(hash_line(line), approval.clone());
    }
    write_approved_lines(&run, &approved).map_err(|error| RunFailure {
        reason: error.to_string(),
        unchanged: rules_file_untouched,
    })?;
    // The hashes now keep the adopted lines live, so the marker can go.
    if action == ApprovalAction::Adopt {
        remove_adopt_marker(&run).map_err(|error| RunFailure {
            reason: format!("could not remove {ADOPT_MARKER_FILE}, {error}"),
            unchanged: false,
        })?;
    }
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

/// Runs `request hub-rules ACTION FILE` in the run folder,
/// where FILE holds the payload, and passes on the exit code.
/// `request` reads FILE once and finds an earlier request by
/// the file's bytes and the working folder. So this function deletes
/// FILE when `request` exits, and a rerun with the same payload
/// reaches the same request. `retry` passes `--retry`, so `request`
/// asks again when that request's run failed and changed nothing.
fn ask_for_approval(
    request_approval: &Path,
    run: &RunFolder,
    action: ApprovalAction,
    payload: &RulesPayload,
    retry: bool,
) -> Result<Outcome, HubError> {
    let request = run
        .path()
        .join(format!(".rules-request.{}.json", std::process::id()));
    let text = serde_json::to_string(payload).expect("a payload of strings always serializes");
    fs::write(&request, text).map_err(|source| HubError::File {
        path: request.clone(),
        source,
    })?;
    let mut command = Command::new(request_approval);
    // `request` takes `--retry` only before the tool's name.
    if retry {
        command.arg("--retry");
    }
    let status = command
        .args(["hub-rules", action.as_str()])
        .arg(&request)
        .current_dir(run.path())
        .status();
    let _ = fs::remove_file(&request);
    let status = status.map_err(|source| HubError::File {
        path: request_approval.to_owned(),
        source,
    })?;
    // A program killed by a signal has no code, and counts as failed.
    match status.code().and_then(|code| u8::try_from(code).ok()) {
        Some(0) => Ok(Outcome { lines: Vec::new() }),
        Some(code) => Err(HubError::Exited(code)),
        None => Err(HubError::Exited(1)),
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

/// Reads `rules-adopt-pending`, where a missing file means no marker.
fn read_adopt_marker(run: &RunFolder) -> Result<Option<AdoptMarker>, HubError> {
    let Some(text) = run.read_file_if_exists(ADOPT_MARKER_FILE)? else {
        return Ok(None);
    };
    let marker = serde_json::from_str(&text).map_err(|error| HubError::File {
        path: run.path().join(ADOPT_MARKER_FILE),
        source: error.into(),
    })?;
    Ok(Some(marker))
}

/// Removes `rules-adopt-pending`, where a missing file is no error.
fn remove_adopt_marker(run: &RunFolder) -> io::Result<()> {
    match fs::remove_file(run.path().join(ADOPT_MARKER_FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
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

/// Splits `rules.md` into kept lines and ended rules, then lists each kept
/// rule the user has not approved in `unapproved`. Through the date in
/// `rules-adopt-pending`, such rules stay live instead.
///
/// # Errors
///
/// `HubError::File` when `rules.md`, `rules-approved.json` or
/// `rules-adopt-pending` cannot be read or parsed.
pub(crate) fn read_sorted_rules(
    run: &RunFolder,
    tools: &Tools<'_>,
    today: Date,
) -> Result<SortedRules, HubError> {
    let mut sorted = sort_rules(&run.read_optional_file("rules.md")?, tools, today);
    let approved = read_approved_lines(run)?;
    let unapproved: Vec<String> = sorted
        .kept
        .iter()
        .filter(|line| is_rule_line(line) && !approved.lines.contains_key(&hash_line(line)))
        .cloned()
        .collect();
    if unapproved.is_empty() {
        return Ok(sorted);
    }
    match read_adopt_marker(run)? {
        Some(marker) if today <= marker.until => {
            sorted.warnings.push(format!(
                "{} unapproved rules stay live through {}; run hub rules adopt",
                unapproved.len(),
                marker.until
            ));
            return Ok(sorted);
        }
        Some(marker) => sorted.warnings.push(format!(
            "unapproved rules stopped counting after {}; run hub rules adopt",
            marker.until
        )),
        None => {}
    }
    sorted.live_count -= unapproved.len();
    sorted.unapproved = unapproved;
    Ok(sorted)
}

/// Returns whether a line of `rules.md` is a rule, which is any line but a
/// blank one or a `#` heading. Older folders hold rules without `- `, such
/// as `--model 'NAME'`.
fn is_rule_line(line: &str) -> bool {
    !line.trim().is_empty() && !line.starts_with('#')
}

/// Splits `rules.md` text into kept lines and ended rules.
fn sort_rules(text: &str, tools: &Tools<'_>, today: Date) -> SortedRules {
    let mut sorted = SortedRules::default();
    // `card list` runs at most once, on the first rule that names a card.
    let mut card_list = None;
    for line in text.lines() {
        let is_rule = is_rule_line(line);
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
