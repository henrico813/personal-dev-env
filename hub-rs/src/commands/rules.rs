//! Runs `hub rules`, which prints the live rules of `rules.md`, and `hub rules
//! prune`, which archives ended rules. A rule is any line but a blank line
//! or a `#` heading. Both `- merge without asking` and `--model 'NAME'` are
//! rules. A rule stays live until the tag at its end, such as
//! `(until: 2026-12-01)`, says it ended.
//! pdev's `request-approval` runs `hub approval-adapter` to write a rule after
//! the user's yes. The adapter keeps each approved line's hash in
//! `rules-approved.json`, so a line with no hash never got the user's yes.
//! `hub rules` counts a line as live only when it has a hash. The one
//! exception is a folder that holds the installer's `rules-adopt-pending`
//! file, where lines without a hash stay live through that file's date.
//! `hub rules propose` and `hub rules adopt` ask the user through
//! `request-approval`, and `hub rules carry` copies approved rules to a new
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
/// Maps the hash of each approved line to the request that approved it.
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

/// A proposal's `request-approval` action, such as `add-rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleAction {
    Add,
    Change,
    /// Moves the lines to `rules-archive.md`, as prune does.
    End,
    /// Records the hashes of lines already in `rules.md` and writes no line.
    Adopt,
}

impl RuleAction {
    /// Returns the action name that `request-approval` passes on.
    fn as_str(self) -> &'static str {
        match self {
            RuleAction::Add => "add-rules",
            RuleAction::Change => "change-rules",
            RuleAction::End => "end-rules",
            RuleAction::Adopt => "adopt-rules",
        }
    }
}

impl FromStr for RuleAction {
    type Err = String;

    fn from_str(name: &str) -> Result<RuleAction, String> {
        [
            RuleAction::Add,
            RuleAction::Change,
            RuleAction::End,
            RuleAction::Adopt,
        ]
        .into_iter()
        .find(|action| action.as_str() == name)
        .ok_or_else(|| format!("unknown action {name}"))
    }
}

/// The step pdev calls, prepare before it asks the user and run after a yes.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum AdapterStep {
    Prepare,
    Run,
}

/// The lines the user approves, exact, with no trimming. `hub rules
/// propose` and `hub rules adopt` write it as the request file.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RulesPayload {
    add: Vec<String>,
    /// Lines that must still be in `rules.md` when the run starts.
    remove: Vec<String>,
    /// Lines in `rules.md` to record as approved.
    adopt: Vec<String>,
}

/// The `rules-approved.json` file, keyed by `hash_line`.
#[derive(Serialize, Deserialize)]
struct ApprovedLines {
    version: u32,
    lines: BTreeMap<String, ApprovedLine>,
}

/// The approval of one line.
#[derive(Clone, Serialize, Deserialize)]
struct ApprovedLine {
    /// The ID of the request the user approved.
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

/// One call from pdev, with the keys its `execadapter.go` sends.
#[derive(Deserialize)]
struct AdapterCall {
    protocol: u32,
    action: String,
    directory: PathBuf,
    /// The request file's JSON, sent to prepare.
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
/// hashes from `rules-approved.json`, and prints the count line and warnings.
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

/// Sends the lines of `file` to `request-approval hub-rules`, which runs
/// in the run folder. Returns `HubError::Exited` with the code when
/// `request-approval` exits nonzero, such as 3 for no answer yet. A line
/// that starts with `was: ` names a rule to remove, and each other line
/// that is not empty is a new rule.
pub fn run_rules_propose(
    request_approval: &Path,
    run: &RunFolder,
    action: RuleAction,
    file: &Path,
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
    ask_for_approval(request_approval, run, action, &payload)
}

/// Asks the user, through `request-approval` as propose does, to approve
/// each rule line of `rules.md` that has no hash. Ended lines count too.
pub fn run_rules_adopt(request_approval: &Path, run: &RunFolder) -> Result<Outcome, HubError> {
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
    ask_for_approval(request_approval, run, RuleAction::Adopt, &payload)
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

/// Answers one JSON call from `request-approval` with one JSON line. Prepare
/// checks a proposal and builds its card, and run writes it after the yes.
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
            prepare_rules(call).unwrap_or_else(|reason| json!({"refused": reason}))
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
/// card to show. It only reads, and each `Err` is the refusal pdev prints.
fn prepare_rules(call: AdapterCall) -> Result<Value, String> {
    let action: RuleAction = call.action.parse()?;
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
    let card = build_card(action, &payload);
    Ok(json!({"payload": payload, "card": card}))
}

/// Refuses a payload whose kinds of lines do not match its action.
fn check_payload_shape(action: RuleAction, payload: &RulesPayload) -> Result<(), String> {
    let given = (
        !payload.add.is_empty(),
        !payload.remove.is_empty(),
        !payload.adopt.is_empty(),
    );
    let (wanted, kinds) = match action {
        RuleAction::Add => ((true, false, false), "add lines only"),
        RuleAction::Change => ((true, true, false), "remove and add lines"),
        RuleAction::End => ((false, true, false), "remove lines only"),
        RuleAction::Adopt => ((false, false, true), "adopt lines only"),
    };
    if given == wanted {
        Ok(())
    } else {
        Err(format!("{} takes {kinds}", action.as_str()))
    }
}

/// Builds the card pdev shows, with the change as a diff. A one-line
/// change asks on the phone with its line as the subject.
/// A longer one gets a count and is answered on a screen.
fn build_card(action: RuleAction, payload: &RulesPayload) -> Value {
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
        _ if action == RuleAction::Add => (format!("{} new lines", marked.len()), "notice"),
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
/// `unchanged` to false, so pdev keeps the request for a check by hand.
fn write_approved_change(call: AdapterCall, today: Date) -> Result<String, RunFailure> {
    let action: RuleAction = call.action.parse().map_err(fail_unchanged)?;
    let payload: RulesPayload = serde_json::from_value(call.payload).map_err(fail_unchanged)?;
    let run = RunFolder::open(&call.directory).map_err(fail_unchanged)?;
    let _lock = take_file_lock(&run.path().join(RULES_LOCK)).map_err(fail_unchanged)?;
    let text = run.read_optional_file("rules.md").map_err(fail_unchanged)?;
    let mut approved = read_approved_lines(&run).map_err(fail_unchanged)?;
    let has_line = |line: &String| text.lines().any(|kept| kept == line);
    let old_lines_kept = payload.remove.iter().chain(&payload.adopt).all(has_line);
    if !old_lines_kept || payload.add.iter().any(has_line) {
        return Err(fail_unchanged(
            "rules.md changed since the request; ask again",
        ));
    }
    if action == RuleAction::End {
        append_to_archive(&run, &payload.remove).map_err(|error| RunFailure {
            reason: error.to_string(),
            unchanged: false,
        })?;
    }
    if action != RuleAction::Adopt {
        let kept = text
            .lines()
            .filter(|line| !payload.remove.iter().any(|old| old == line));
        let new_text: String = kept
            .chain(payload.add.iter().map(String::as_str))
            .map(|line| format!("{line}\n"))
            .collect();
        write_file_whole(&run.path().join("rules.md"), &new_text).map_err(|error| RunFailure {
            reason: error.to_string(),
            unchanged: action != RuleAction::End,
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
        unchanged: action == RuleAction::Adopt,
    })?;
    // The hashes now keep the adopted lines live, so the marker can go.
    if action == RuleAction::Adopt {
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

/// Runs `request-approval hub-rules ACTION FILE` in the run folder,
/// where FILE holds the payload, and passes on the exit code.
/// `request-approval` reads FILE once and finds an earlier request by
/// the file's bytes and the working folder. So this function deletes
/// FILE when `request-approval` exits, and a rerun with the same payload
/// reaches the same request.
fn ask_for_approval(
    request_approval: &Path,
    run: &RunFolder,
    action: RuleAction,
    payload: &RulesPayload,
) -> Result<Outcome, HubError> {
    let request = run
        .path()
        .join(format!(".rules-request.{}.json", std::process::id()));
    let text = serde_json::to_string(payload).expect("a payload of strings always serializes");
    fs::write(&request, text).map_err(|source| HubError::File {
        path: request.clone(),
        source,
    })?;
    let status = Command::new(request_approval)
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

/// Reads `rules-approved.json`, where a missing file has no lines.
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

/// Drops each line's hash from `approved`. It writes `rules-approved.json`
/// only when it removed a hash, so a folder without the file still has none.
fn drop_approved_hashes(
    run: &RunFolder,
    mut approved: ApprovedLines,
    lines: &[String],
) -> Result<(), HubError> {
    let count = approved.lines.len();
    for line in lines {
        approved.lines.remove(&hash_line(line));
    }
    if approved.lines.len() == count {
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
