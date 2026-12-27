//! Runs `hub rules`, which prints the rules of `rules.md` that still
//! hold, and `hub rules prune`, which moves ended rules to
//! `rules-archive.md`. A rule is a `- ` line, and a tag at its end,
//! such as `(until: never)`, says when it ends. A rule with no tag stays live.
//!
//! This module also runs `hub approval`, which `request` calls to check a
//! change to `rules.md` and to write it after the user's yes, a yes that
//! only `request` checks.
//!
//! `hub rules propose` and `hub rules adopt` file such a change with
//! `request`, and `hub rules carry` copies approved rules to the next hub's
//! run folder. Read `run_rules_propose` and `ask_for_approval` first.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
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
use crate::shared::run_folder_search::{RUN_PREFIX, is_run_folder_in};
use crate::shared::{HubError, Tools};

/// Past this many live rules, `hub handoff` warns, since every new hub
/// reads them all.
pub(crate) const LIVE_RULE_LIMIT: usize = 40;

/// Prune, carry and each approved change hold this lock from their read
/// of `rules.md` to their last write, so none undoes another.
const RULES_LOCK: &str = "rules.md.lock";
/// Holds each approved line's hash, with the request and day of its approval.
const APPROVED_LINES_FILE: &str = "rules-approved.json";
/// Holds the rules that ended.
const ARCHIVE_FILE: &str = "rules-archive.md";
/// The files an approved change reads or writes. A link in place of one
/// would take a write out of the run folder.
const CHANGE_FILES: [&str; 4] = ["rules.md", ARCHIVE_FILE, APPROVED_LINES_FILE, RULES_LOCK];

/// The widest row a card may hold. Herdr's popup shows 37 columns of a row
/// and cuts the rest with no mark.
const CARD_WIDTH: usize = 37;
/// Ends the card's `where` row, after the run folder's name.
const WHERE_ROW_END: &str = "/rules.md";
/// The rows Herdr's popup has left for the preview under a session line.
const PREVIEW_ROWS: usize = 3;
/// Starts each preview row that goes on with the line of the row above.
const CONTINUED_ROW: &str = ".. ";

/// Starts each line of the FILE of `hub rules propose` that names a rule to
/// remove.
const OLD_RULE_MARK: &str = "was: ";
/// The tool name that `request` finds the adapter `hub approval` by.
const RULES_TOOL: &str = "hub-rules";
/// Goes before the tool's name, and asks again after a run that failed and
/// changed nothing.
const RETRY_OPTION: &str = "--retry";

/// Says in a refusal why a character outside U+0020 to U+007E is refused.
const ONLY_PLAIN_ASCII: &str = "A card shows only plain ASCII characters as they are.";
/// Ends the refusal of a line that `rules.md` holds, which the agent cannot
/// write another way.
const ASK_USER_TO_CORRECT: &str =
    "Ask the user to correct the line in rules.md by hand. Then file the request again.";
/// Ends the refusal of a `remove` or `adopt` line that is no rule, such as a
/// heading.
const LIST_ONLY_RULES: &str =
    "List only rules in the request. Ask the user to edit any other line of rules.md by hand.";
/// Ends the adapter's refusal of a folder that is no hub's run folder.
const RUN_REQUEST_IN_RUN_FOLDER: &str = "Run request in the hub's run folder.";
/// Ends the adapter's refusal of a linked file, once the link is replaced.
const FILE_REQUEST_AGAIN: &str = "Then file the request again.";
/// Ends carry's refusal of a folder that is no hub's run folder.
const NAME_RUN_FOLDERS: &str = "Name a hub's run folder with --from and with --run.";
/// Ends carry's refusal of a linked file, once the link is replaced.
const RUN_CARRY_AGAIN: &str = "Then run hub rules carry again.";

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
pub enum ApprovalAction {
    Add,
    Change,
    /// Moves the lines to `rules-archive.md`, as prune does.
    End,
    /// Records the hashes of lines already in `rules.md` and writes no line.
    Adopt,
}

impl ApprovalAction {
    const EVERY: [ApprovalAction; 4] = [
        ApprovalAction::Add,
        ApprovalAction::Change,
        ApprovalAction::End,
        ApprovalAction::Adopt,
    ];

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
        let known = ApprovalAction::EVERY.map(ApprovalAction::as_str);
        ApprovalAction::EVERY
            .into_iter()
            .find(|action| action.as_str() == name)
            .ok_or_else(|| {
                format!(
                    "unknown action {}. Use one of {}.",
                    replace_refused_characters(name),
                    known.join(", ")
                )
            })
    }
}

/// Where a line of a request comes from, which decides what a refusal tells
/// the agent to do next.
#[derive(Clone, Copy)]
enum LineOrigin {
    /// An `add` line, which the agent wrote and can write another way.
    Proposed,
    /// A `remove` or `adopt` line, which names a line that `rules.md` holds.
    Held,
}

impl LineOrigin {
    /// Picks the next step for a refused line. The agent cannot write a held
    /// line another way, so `held_fix` sends it to the user.
    fn pick_fix<'a>(self, own_fix: &'a str, held_fix: &'a str) -> &'a str {
        match self {
            LineOrigin::Proposed => own_fix,
            LineOrigin::Held => held_fix,
        }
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
/// adopt` write that file from this struct.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RuleLines {
    add: Vec<String>,
    /// Lines to take out of `rules.md`, which must hold each one once.
    remove: Vec<String>,
    /// Lines in `rules.md` to record as approved.
    adopt: Vec<String>,
}

/// What prepare saves for run, which is all that run writes.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovedPayload {
    /// The path the card named, with every link in it resolved.
    folder: String,
    lines: RuleLines,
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

/// One call from `request`, as JSON on standard input.
#[derive(Deserialize)]
struct AdapterCall {
    protocol: u32,
    action: String,
    /// The folder `request` ran in, which must be a hub's run folder.
    directory: PathBuf,
    /// The JSON of the file the agent passed to `request`, sent to prepare.
    /// Hub reads the lines from the call's text, as `PrepareInput` says.
    #[serde(default)]
    input: Value,
    #[serde(default)]
    request_id: String,
    /// What prepare returned for the request, sent to run.
    #[serde(default)]
    payload: Value,
}

/// The agent's file inside a prepare call, read from the call's text. There
/// serde refuses a key written twice, where a parsed `Value` keeps the last
/// copy without a word.
#[derive(Deserialize)]
struct PrepareInput {
    input: RuleLines,
}

/// The saved payload inside a run call, read from the call's text as
/// `PrepareInput` is.
#[derive(Deserialize)]
struct RunInput {
    payload: ApprovedPayload,
}

/// A change that passed every check that needs no read of `rules.md`.
struct CheckedChange {
    action: ApprovalAction,
    lines: RuleLines,
    /// The hub's folder, with every link in its path resolved.
    run: RunFolder,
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

/// Files the lines of `file` with `request hub-rules`, as `ask_for_approval`
/// says. A line that starts with `was: ` names a rule to remove, and each
/// other line that is not empty is a new rule.
///
/// # Errors
/// Returns `HubError::Usage`, and files nothing, when the kinds of lines do
/// not fit `action`. Returns `HubError::Exited` when `request` exits nonzero.
pub fn run_rules_propose(
    request_program: &Path,
    run: &RunFolder,
    action: ApprovalAction,
    file: &Path,
    retry: bool,
) -> Result<Outcome, HubError> {
    let text = fs::read_to_string(file).map_err(|source| HubError::File {
        path: file.to_owned(),
        source,
    })?;
    let mut lines = RuleLines::default();
    for line in text.lines().filter(|line| !line.is_empty()) {
        match line.strip_prefix(OLD_RULE_MARK) {
            Some(old) => lines.remove.push(old.to_owned()),
            None => lines.add.push(line.to_owned()),
        }
    }
    if check_payload_shape(action, &lines).is_err() {
        return Err(HubError::Usage(describe_file_misfit(action).to_owned()));
    }
    ask_for_approval(request_program, run, action, &lines, retry)
}

/// Files one request, as `ask_for_approval` says, to approve each `- ` line
/// of `rules.md` that has no hash. Ended lines count too. It files nothing
/// when every line has a hash.
pub fn run_rules_adopt(
    request_program: &Path,
    run: &RunFolder,
    retry: bool,
) -> Result<Outcome, HubError> {
    let text = run.read_optional_file("rules.md")?;
    let approved = read_approved_lines(run)?;
    let mut lines = RuleLines::default();
    for line in text.lines().filter(|line| line.starts_with("- ")) {
        let is_approved = approved.lines.contains_key(&hash_line(line));
        let is_listed = lines.adopt.iter().any(|seen| seen == line);
        if !is_approved && !is_listed {
            lines.adopt.push(line.to_owned());
        }
    }
    if lines.adopt.is_empty() {
        return Ok(Outcome::from_line("nothing to adopt"));
    }
    ask_for_approval(request_program, run, ApprovalAction::Adopt, &lines, retry)
}

/// Copies each live rule that has a hash from the run folder `old` to `new`,
/// and asks the user nothing. Each copied approval gets a `from` field that
/// names the old folder. A rule without a hash stays behind, and so does one
/// of a form that `hub approval` refuses, which no later request could name.
///
/// # Errors
/// Returns `HubError::Usage`, and copies nothing, when `hub approval` would
/// refuse a change in either folder, or when both name one folder.
pub fn run_rules_carry(
    tools: &Tools<'_>,
    old: &RunFolder,
    new: &RunFolder,
    today: Date,
) -> Result<Outcome, HubError> {
    let old = open_carry_folder(old, tools.runs_folder)?;
    let new = open_carry_folder(new, tools.runs_folder)?;
    // Carry would wait forever on its own lock if it locked one folder
    // twice.
    if old.path() == new.path() {
        return Err(HubError::Usage(
            "--from names the same folder as --run".to_owned(),
        ));
    }
    let _old_lock = take_file_lock(&old.path().join(RULES_LOCK))?;
    let _new_lock = take_file_lock(&new.path().join(RULES_LOCK))?;
    let sorted = sort_rules(&old.read_optional_file("rules.md")?, tools, today);
    let old_approved = read_approved_lines(&old)?;
    let mut new_text = new.read_optional_file("rules.md")?;
    let mut new_approved = read_approved_lines(&new)?;
    let from = old.path().display().to_string();
    let (mut carried, mut unapproved, mut unshowable) = (0, 0, 0);
    for line in sorted.kept.iter().filter(|line| line.starts_with("- ")) {
        let hash = hash_line(line);
        let Some(approval) = old_approved.lines.get(&hash) else {
            unapproved += 1;
            continue;
        };
        let one_line = RuleLines {
            adopt: vec![line.clone()],
            ..RuleLines::default()
        };
        if check_line_forms(&one_line).is_err() {
            unshowable += 1;
            continue;
        }
        let has_line = new_text.lines().any(|kept| kept == line);
        let has_hash = new_approved.lines.contains_key(&hash);
        if has_line && has_hash {
            continue;
        }
        // The new folder may already hold the line, such as one copied by
        // hand, or only its hash. Add the part it lacks. When the new
        // folder already has the hash, keep its approval entry as it is.
        if !has_line {
            let lacks_line_end = !new_text.is_empty() && !new_text.ends_with('\n');
            if lacks_line_end {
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
        write_approved_lines(&new, &new_approved)?;
    }
    let mut summary =
        format!("carried {carried} approved live rules; left out {unapproved} without approval");
    if unshowable > 0 {
        summary.push_str(&format!(" and {unshowable} that a card cannot show"));
    }
    Ok(Outcome::from_line(summary))
}

/// Returns the old or the new folder of a carry with every link resolved,
/// after the folder checks of `hub approval`. Carry asks the user nothing, so
/// it writes only where an approved change could.
fn open_carry_folder(folder: &RunFolder, runs_folder: &Path) -> Result<RunFolder, HubError> {
    let run =
        open_hub_folder(folder.path(), runs_folder, NAME_RUN_FOLDERS).map_err(HubError::Usage)?;
    check_files_are_plain(&run, RUN_CARRY_AGAIN).map_err(HubError::Usage)?;
    Ok(run)
}

/// Says which lines the FILE of `hub rules propose` holds for the action,
/// for a FILE that does not fit it.
fn describe_file_misfit(action: ApprovalAction) -> &'static str {
    match action {
        ApprovalAction::Add => {
            "FILE holds no new rule, or a 'was: ' line. Without a flag, each line of FILE \
             is a new rule. Pass --change to replace rules, or --end to end them."
        }
        ApprovalAction::Change => {
            "with --change, FILE holds at least one 'was: ' line and one new rule. \
             Pass no flag to only add rules, or --end to only end them."
        }
        ApprovalAction::End => {
            "with --end, FILE holds 'was: ' lines only, and at least one. \
             Pass --change to also add rules, or no flag to only add them."
        }
        ApprovalAction::Adopt => "adopt takes no FILE. Run hub rules adopt.",
    }
}

/// Runs `request [--retry] hub-rules ACTION FILE` in the run folder, where
/// FILE holds `lines` as JSON, and lets `request` print its own lines.
/// `request` finds an earlier request by the action, the bytes of FILE and
/// the folder it runs in. So this function deletes FILE when `request`
/// exits, and a rerun with the same lines reaches the same request.
///
/// # Errors
/// Returns `HubError::Exited` with the code of `request` when that is not 0,
/// and with what the agent does next.
fn ask_for_approval(
    request_program: &Path,
    run: &RunFolder,
    action: ApprovalAction,
    lines: &RuleLines,
    retry: bool,
) -> Result<Outcome, HubError> {
    let request_file = run
        .path()
        .join(format!(".rules-request.{}.json", std::process::id()));
    let text = serde_json::to_string(lines).expect("lists of text always serialize");
    fs::write(&request_file, text).map_err(|source| HubError::File {
        path: request_file.clone(),
        source,
    })?;
    let mut command = Command::new(request_program);
    // `request` takes `--retry` only before the tool's name.
    if retry {
        command.arg(RETRY_OPTION);
    }
    let status = command
        .args([RULES_TOOL, action.as_str()])
        .arg(&request_file)
        .current_dir(run.path())
        .status();
    let _ = fs::remove_file(&request_file);
    let status = status.map_err(|source| HubError::File {
        path: request_program.to_owned(),
        source,
    })?;
    // A program killed by a signal has no code, and counts as failed.
    let code = status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(1);
    if code == 0 {
        return Ok(Outcome { lines: Vec::new() });
    }
    Err(HubError::Exited {
        code,
        next_step: describe_next_step(code),
    })
}

/// Says what the agent does after `request` exits with `code`, in words of
/// the `hub` command it ran. `request` words its own hints for an agent that
/// ran it by hand, with a FILE that `ask_for_approval` already deleted.
fn describe_next_step(code: u8) -> String {
    let next_step = match code {
        2 => {
            "request refused the change and asked the user nothing, and its line above \
             says why. hub runs request for you, so fix that in FILE, in rules.md or \
             with --run. Then run this hub command again."
        }
        3 => {
            "the user has not answered yet. Run this same hub command again later to \
             read the answer. Do not run request yourself."
        }
        4 => "the user said no, so no rule changed.",
        5 => {
            "the user said yes, but the write failed and changed no file. To ask again, \
             run this same hub command with --retry."
        }
        6 => {
            "the write was cut off, so rules.md may be half changed. Ask the user to \
             check rules.md and rules-approved.json by hand."
        }
        _ => {
            return format!(
                "request exited {code}, and its line above says why. Fix that, then run \
                 this hub command again."
            );
        }
    };
    next_step.to_owned()
}

/// Answers one JSON call from `request` with one JSON line, where a refusal
/// or a failed run is an `Ok` reply. `runs_folder` is the folder hubs make
/// their run folders in, and a change to a folder that is not right inside it
/// is refused.
///
/// # Errors
/// Returns an error only when the call does not parse or its protocol is not
/// 1, and `request` then treats a run as possibly made.
pub fn run_approval_adapter(
    step: AdapterStep,
    call_text: &str,
    runs_folder: &Path,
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
        AdapterStep::Prepare => prepare_rule_change(&call, call_text, runs_folder)
            .unwrap_or_else(|reason| json!({"refused": reason})),
        AdapterStep::Run => match write_approved_change(&call, call_text, runs_folder, today) {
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

/// Checks a proposal and returns the payload and the approval card, which
/// both come from the lines read here. It only reads files, and each `Err`
/// holds the refusal text that `request` prints.
fn prepare_rule_change(
    call: &AdapterCall,
    call_text: &str,
    runs_folder: &Path,
) -> Result<Value, String> {
    let change = check_rule_change(AdapterStep::Prepare, call, call_text, runs_folder)?;
    let text = change
        .run
        .read_optional_file("rules.md")
        .map_err(|error| error.to_string())?;
    check_lines_fit_rules(&change.lines, &text)?;
    let card = build_approval_card(change.action, &change.lines, change.run.path());
    let payload = ApprovedPayload {
        folder: change.run.path().to_string_lossy().into_owned(),
        lines: change.lines,
    };
    Ok(json!({"payload": payload, "card": card}))
}

/// Checks one call's change for prepare and for run alike, in every way that
/// needs no read of `rules.md`. Each `Err` is a refusal that says what is
/// wrong.
fn check_rule_change(
    step: AdapterStep,
    call: &AdapterCall,
    call_text: &str,
    runs_folder: &Path,
) -> Result<CheckedChange, String> {
    let action: ApprovalAction = call.action.parse()?;
    let (lines, saved_folder) = read_call_lines(step, call, call_text)?;
    check_payload_shape(action, &lines)?;
    check_line_forms(&lines)?;
    let run = open_hub_folder(&call.directory, runs_folder, RUN_REQUEST_IN_RUN_FOLDER)?;
    let folder_now = run.path().to_string_lossy();
    if let Some(saved_folder) = saved_folder.filter(|saved| *saved != folder_now) {
        return Err(format!(
            "the folder is now {folder_now}, and the card named {}. \
             File the request again.",
            replace_refused_characters(&saved_folder)
        ));
    }
    check_files_are_plain(&run, FILE_REQUEST_AGAIN)?;
    Ok(CheckedChange { action, lines, run })
}

/// Reads the step's lines from the call's text, and for run the folder that
/// prepare saved with them. Serde also reads a list as a struct's fields in
/// order, so a body that is no JSON object is refused first.
fn read_call_lines(
    step: AdapterStep,
    call: &AdapterCall,
    call_text: &str,
) -> Result<(RuleLines, Option<String>), String> {
    match step {
        AdapterStep::Prepare => {
            if !call.input.is_object() {
                return Err("the request file does not hold one JSON object".to_owned());
            }
            let PrepareInput { input } =
                serde_json::from_str(call_text).map_err(|error| describe_input_error(&error))?;
            Ok((input, None))
        }
        AdapterStep::Run => {
            // A payload that is no object has no `lines`, so this refuses both.
            if !call.payload["lines"].is_object() {
                return Err(
                    "the payload is not one that prepare returned. File the request again."
                        .to_owned(),
                );
            }
            let RunInput { payload } =
                serde_json::from_str(call_text).map_err(|error| describe_input_error(&error))?;
            Ok((payload.lines, Some(payload.folder)))
        }
    }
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

/// Refuses lines whose kinds do not match the action.
fn check_payload_shape(action: ApprovalAction, lines: &RuleLines) -> Result<(), String> {
    let adds = !lines.add.is_empty();
    let removes = !lines.remove.is_empty();
    let adopts = !lines.adopt.is_empty();
    let (fits, kinds) = match action {
        ApprovalAction::Add => (adds && !removes && !adopts, "add lines only"),
        ApprovalAction::Change => (adds && removes && !adopts, "remove and add lines"),
        ApprovalAction::End => (!adds && removes && !adopts, "remove lines only"),
        ApprovalAction::Adopt => (!adds && !removes && adopts, "adopt lines only"),
    };
    if fits {
        Ok(())
    } else {
        Err(format!(
            "{} takes {kinds}. Change the lists in the request file to fit.",
            action.as_str()
        ))
    }
}

/// Refuses a line that a card could not show as `rules.md` would hold it, in
/// every list alike. The character check comes first, so no later message
/// prints a refused character raw.
fn check_line_forms(lines: &RuleLines) -> Result<(), String> {
    let proposed = lines.add.iter().map(|line| (line, LineOrigin::Proposed));
    let held = lines.remove.iter().chain(&lines.adopt);
    let every_line = proposed.chain(held.map(|line| (line, LineOrigin::Held)));
    let mut seen = BTreeSet::new();
    for (line, origin) in every_line {
        if let Some(refused) = line.chars().find(|character| !is_plain_ascii(*character)) {
            return Err(format!(
                "'{}' holds U+{:04X}. {ONLY_PLAIN_ASCII} {}",
                replace_refused_characters(line),
                u32::from(refused),
                origin.pick_fix(
                    "Write the line with plain ASCII characters only.",
                    ASK_USER_TO_CORRECT
                )
            ));
        }
        if line.ends_with(' ') {
            return Err(format!(
                "'{line}' ends in a space, which a card cannot show. {}",
                origin.pick_fix("Write the line without it.", ASK_USER_TO_CORRECT)
            ));
        }
        if !line.starts_with("- ") {
            return Err(format!(
                "'{line}' does not start with '- ', so it is not a rule. {}",
                origin.pick_fix("Start the line with '- '.", LIST_ONLY_RULES)
            ));
        }
        if !seen.insert(line.as_str()) {
            return Err(format!("'{line}' is listed twice. List each line once."));
        }
    }
    Ok(())
}

/// Tells whether the character is one of U+0020 to U+007E. A rule line and
/// a run folder's name hold no other, since a card draws each of these as
/// itself, one column wide.
fn is_plain_ascii(character: char) -> bool {
    (' '..='~').contains(&character)
}

/// Returns `text` with each character that is not plain ASCII written as its
/// code point, such as `<U+001B>`, so a message never prints one raw.
fn replace_refused_characters(text: &str) -> String {
    text.chars()
        .map(|character| {
            if is_plain_ascii(character) {
                character.to_string()
            } else {
                format!("<U+{:04X}>", u32::from(character))
            }
        })
        .collect()
}

/// Returns the card's `where` row for a run folder, such as
/// `herdr-hub.c1a/rules.md`.
fn format_where_row(folder: &Path) -> String {
    let folder_name = folder
        .file_name()
        .map_or_else(|| folder.to_string_lossy(), |name| name.to_string_lossy());
    format!("{folder_name}{WHERE_ROW_END}")
}

/// Returns the hub run folder at `directory` with every link in its path
/// resolved, so the card names the folder that run writes to. It refuses a
/// resolved folder that is no `herdr-hub.*` folder right in `runs_folder`,
/// and one whose name the card's `where` row cannot show whole. `folder_fix`
/// ends the refusal of a folder that is no run folder, with the caller's
/// next step.
fn open_hub_folder(
    directory: &Path,
    runs_folder: &Path,
    folder_fix: &str,
) -> Result<RunFolder, String> {
    let Ok(resolved) = fs::canonicalize(directory) else {
        return Err(format!(
            "no folder at {}. {folder_fix}",
            replace_refused_characters(&directory.to_string_lossy())
        ));
    };
    let Some(path_text) = resolved.to_str() else {
        return Err("the folder's path is not UTF-8 text. Rename the folder.".to_owned());
    };
    // A link in the path of `runs_folder` is resolved too, as the folder's is.
    let runs_folder = fs::canonicalize(runs_folder).unwrap_or_else(|_| runs_folder.to_owned());
    // `hub watch start` runs this test on the path as given. So it takes a
    // `herdr-hub.*` link to a folder in another place, which this refuses.
    if !is_run_folder_in(&resolved, &runs_folder) {
        return Err(format!(
            "{} is no hub run folder. Hubs make their run folders as \
             {}/{RUN_PREFIX}*. {folder_fix}",
            replace_refused_characters(path_text),
            replace_refused_characters(&runs_folder.to_string_lossy())
        ));
    }
    // The path above the name is the runs folder's, which no request picks.
    // It may hold any character, such as an accent in a home folder's name.
    let folder_name = resolved.file_name().unwrap_or_default().to_string_lossy();
    if let Some(refused) = folder_name
        .chars()
        .find(|character| !is_plain_ascii(*character))
    {
        return Err(format!(
            "the run folder's name holds U+{:04X}. {ONLY_PLAIN_ASCII} \
             Give the run folder a name of plain ASCII characters.",
            u32::from(refused)
        ));
    }
    let row_length = format_where_row(&resolved).len();
    if row_length > CARD_WIDTH {
        return Err(format!(
            "The name of {path_text} is {} characters long. A card shows at most {} \
             characters of a run folder's name. Give the run folder a shorter name.",
            row_length - WHERE_ROW_END.len(),
            CARD_WIDTH - WHERE_ROW_END.len()
        ));
    }
    RunFolder::open(&resolved).map_err(|error| error.to_string())
}

/// Refuses a run folder where a file the change reads or writes is a link.
/// `after_fix` ends the refusal with the caller's step after the link is gone.
fn check_files_are_plain(run: &RunFolder, after_fix: &str) -> Result<(), String> {
    for name in CHANGE_FILES {
        let is_link = fs::symlink_metadata(run.path().join(name))
            .is_ok_and(|metadata| metadata.file_type().is_symlink());
        if is_link {
            return Err(format!(
                "{name} in {} is a link. Hub writes only plain files in a run folder. \
                 Replace the link with the file itself. {after_fix}",
                run.path().display()
            ));
        }
    }
    Ok(())
}

/// Refuses lines that the text of `rules.md` cannot take as the card shows
/// them. A remove line must be there once, an adopt line at least once and an
/// add line not at all.
fn check_lines_fit_rules(lines: &RuleLines, text: &str) -> Result<(), String> {
    let count_copies = |line: &String| text.lines().filter(|kept| kept == line).count();
    for line in &lines.remove {
        match count_copies(line) {
            0 => return Err(format!("'{line}' is not in rules.md")),
            1 => {}
            count => {
                return Err(format!(
                    "rules.md holds '{line}' {count} times. Ask the user to remove the \
                     extra copies by hand. Then file the request again."
                ));
            }
        }
    }
    if let Some(line) = lines.adopt.iter().find(|line| count_copies(line) == 0) {
        return Err(format!("'{line}' is not in rules.md"));
    }
    if let Some(line) = lines.add.iter().find(|line| count_copies(line) > 0) {
        return Err(format!("'{line}' is already in rules.md"));
    }
    Ok(())
}

/// Builds the approval card. Its `full` text holds the folder's whole path
/// and every line whole, and its preview holds the rows that fit the popup.
fn build_approval_card(action: ApprovalAction, lines: &RuleLines, folder: &Path) -> Value {
    let marked: Vec<(&str, &String)> = lines
        .remove
        .iter()
        .map(|line| ("-", line))
        .chain(lines.add.iter().map(|line| ("+", line)))
        // An adopt line gets two spaces for its mark, since `rules.md` keeps it.
        .chain(lines.adopt.iter().map(|line| ("  ", line)))
        .collect();
    let diff: Vec<String> = marked
        .iter()
        .map(|(mark, line)| format!("{mark}{line}"))
        .collect();
    // The phone question shows the subject and not the diff. So it asks only
    // about one line that fits a row, and any other change gets a count.
    let (subject, phone) = match marked.as_slice() {
        [(_, line)] if line.chars().count() <= CARD_WIDTH => (line.to_string(), "ask"),
        _ => (describe_line_count(action, marked.len()), "notice"),
    };
    let preview_rows = cut_preview_rows(diff.iter().flat_map(|line| wrap_diff_line(line)));
    json!({
        "tool": "Hub",
        "action": action.as_str().replace('-', " "),
        "target": "",
        "where": format_where_row(folder),
        "subject": subject,
        "preview": {"text": preview_rows.join("\n")},
        "full": format!("rules.md in {}\n{}", folder.display(), diff.join("\n")),
        "risk": "normal",
        "phone": phone,
    })
}

/// Returns the subject of a change that is not one short line, such as
/// `2 new lines`.
fn describe_line_count(action: ApprovalAction, count: usize) -> String {
    let kind = if action == ApprovalAction::Add {
        "new "
    } else {
        ""
    };
    let noun = if count == 1 { "line" } else { "lines" };
    format!("{count} {kind}{noun}")
}

/// Splits one diff line into rows of at most `CARD_WIDTH` characters and
/// drops no character. It cuts after a space where one fits, and each row
/// after the first starts with `CONTINUED_ROW`.
fn wrap_diff_line(line: &str) -> Vec<String> {
    let characters: Vec<char> = line.chars().collect();
    let mut rest = characters.as_slice();
    let mut rows = Vec::new();
    loop {
        let start = if rows.is_empty() { "" } else { CONTINUED_ROW };
        let room = CARD_WIDTH - start.len();
        let cut = if rest.len() <= room {
            rest.len()
        } else {
            let last_space = rest[..room].iter().rposition(|character| *character == ' ');
            last_space.map_or(room, |space| space + 1)
        };
        let (row, after) = rest.split_at(cut);
        rows.push(format!("{start}{}", row.iter().collect::<String>()));
        if after.is_empty() {
            return rows;
        }
        rest = after;
    }
}

/// Keeps the rows that fit the popup. When some do not fit, the last row
/// kept counts the rows left out, so no row is hidden without a mark.
fn cut_preview_rows(rows: impl Iterator<Item = String>) -> Vec<String> {
    let mut rows: Vec<String> = rows.collect();
    if rows.len() > PREVIEW_ROWS {
        let left_out = rows.len() - (PREVIEW_ROWS - 1);
        rows.truncate(PREVIEW_ROWS - 1);
        rows.push(format!("({left_out} more rows; v shows all)"));
    }
    rows
}

/// Writes an approved change after every check of prepare passed again. A
/// failure that may have left a file changed sets `unchanged` to false, so
/// `request` keeps the request for a check by hand.
fn write_approved_change(
    call: &AdapterCall,
    call_text: &str,
    runs_folder: &Path,
    today: Date,
) -> Result<String, RunFailure> {
    let change = check_rule_change(AdapterStep::Run, call, call_text, runs_folder)
        .map_err(fail_unchanged)?;
    let CheckedChange { action, lines, run } = &change;
    // This first read comes before the lock, so a refused change makes no
    // lock file.
    read_files_for_run(run, lines)?;
    let _lock = take_file_lock(&run.path().join(RULES_LOCK)).map_err(fail_unchanged)?;
    let (text, mut approved) = read_files_for_run(run, lines)?;
    // The writes run in this order, archive, then `rules.md`, then the hash
    // file. Each failure reports as unchanged only when no earlier write ran.
    let archive_untouched = *action != ApprovalAction::End;
    let rules_file_untouched = *action == ApprovalAction::Adopt;
    if *action == ApprovalAction::End {
        append_to_archive(run, &lines.remove).map_err(|error| RunFailure {
            reason: error.to_string(),
            unchanged: false,
        })?;
    }
    if *action != ApprovalAction::Adopt {
        let kept = text
            .lines()
            .filter(|line| !lines.remove.iter().any(|old| old == line));
        let new_text: String = kept
            .chain(lines.add.iter().map(String::as_str))
            .map(|line| format!("{line}\n"))
            .collect();
        write_file_whole(&run.path().join("rules.md"), &new_text).map_err(|error| RunFailure {
            reason: error.to_string(),
            unchanged: archive_untouched,
        })?;
    }
    for line in &lines.remove {
        approved.lines.remove(&hash_line(line));
    }
    let approval = ApprovedLine {
        request: call.request_id.clone(),
        approved: today,
        from: None,
    };
    for line in lines.add.iter().chain(&lines.adopt) {
        approved.lines.insert(hash_line(line), approval.clone());
    }
    write_approved_lines(run, &approved).map_err(|error| RunFailure {
        reason: error.to_string(),
        unchanged: rules_file_untouched,
    })?;
    Ok(format!(
        "approved; added {}, removed {} and adopted {} lines in rules.md",
        lines.add.len(),
        lines.remove.len(),
        lines.adopt.len()
    ))
}

/// Reads `rules.md` and the approved hashes for run. It fails with no file
/// changed when `rules.md` no longer fits the lines, or when the hash file
/// is damaged.
fn read_files_for_run(
    run: &RunFolder,
    lines: &RuleLines,
) -> Result<(String, ApprovedLines), RunFailure> {
    let text = run.read_optional_file("rules.md").map_err(fail_unchanged)?;
    if check_lines_fit_rules(lines, &text).is_err() {
        return Err(fail_unchanged(
            "rules.md changed since the request; ask again",
        ));
    }
    let approved = read_approved_lines(run).map_err(fail_unchanged)?;
    Ok((text, approved))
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

/// Appends the lines to `rules-archive.md`, making it when missing. It
/// follows no symbolic link at that path.
fn append_to_archive(run: &RunFolder, lines: &[String]) -> Result<(), HubError> {
    let archive = run.path().join(ARCHIVE_FILE);
    let appended = OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&archive)
        .and_then(|mut file| lines.iter().try_for_each(|line| writeln!(file, "{line}")));
    appended.map_err(|source| HubError::File {
        path: archive,
        source,
    })
}
