//! Runs `hub rules`, which prints the rules of `rules.md` that still
//! hold, and `hub rules prune`, which moves ended rules to
//! `rules-archive.md`. A rule is a `- ` line, and a tag at its end,
//! such as `(until: never)`, says when it ends. A rule with no tag stays live.
//!
//! `hub rules add`, `change` and `end` ask the user before a rule changes.
//! Read `run_rule_change` first, then `find_or_store_ask` and
//! `send_ask_to_program`.
//!
//! `hub rules import` asks the same way, once, about every rule that
//! `rules.md` holds with no approval. With an old run folder it asks nothing
//! and copies the rules the user approved there, in `copy_approved_rules`.
//!
//! This module also runs `hub approval`, which `request` calls to check a
//! change to `rules.md` and to write it after the user's yes, a yes that
//! only `request` checks.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::sync::LazyLock;

use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp, Zoned};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::Outcome;
use crate::external::cards::{CardKey, ListedCard, Stage};
use crate::shared::run_folder::{RunFolder, take_file_lock, write_file_whole};
use crate::shared::run_folder_search::{RUN_PREFIX, is_run_folder_in};
use crate::shared::{HubError, Tools, facts};

/// Past this many live rules, `hub handoff` warns, since every new hub
/// reads them all.
pub(crate) const LIVE_RULE_LIMIT: usize = 40;

/// Prune and each approved change hold this lock from their read of
/// `rules.md` to their last write, so neither undoes the other.
const RULES_LOCK: &str = "rules.md.lock";
/// Holds each approved line's hash, with the request and day of its approval.
const APPROVED_LINES_FILE: &str = "rules-approved.json";
/// Holds the rules that ended and the old line of each changed rule.
const ARCHIVE_FILE: &str = "rules-archive.md";
/// The files an approved change reads or writes. A link in place of one
/// would take a write out of the run folder.
const CHANGE_FILES: [&str; 4] = ["rules.md", ARCHIVE_FILE, APPROVED_LINES_FILE, RULES_LOCK];
/// Holds each `add`, `change` and `end` ask whose last answer has not been
/// read, so a rerun of the same command reads that answer.
const WAITING_FILE: &str = "rules-waiting.json";
/// The files a rules command reads or writes, which `hub approval` or the
/// command itself opens.
const COMMAND_FILES: [&str; 5] = [
    "rules.md",
    ARCHIVE_FILE,
    APPROVED_LINES_FILE,
    RULES_LOCK,
    WAITING_FILE,
];

/// The widest row a card may hold. Herdr's popup shows 37 columns of a row
/// and cuts the rest with no mark.
const CARD_WIDTH: usize = 37;
/// Ends the card's `where` row, after the run folder's name.
const WHERE_ROW_END: &str = "/rules.md";
/// The rows Herdr's popup has left for the preview under a session line.
const PREVIEW_ROWS: usize = 3;
/// Starts each preview row that goes on with the line of the row above.
const CONTINUED_ROW: &str = ".. ";

/// Says in a refusal why a character outside U+0020 to U+007E is refused.
const ONLY_PLAIN_ASCII: &str = "A card shows only plain ASCII characters as they are.";
/// Starts the next step for a refused line that `rules.md` holds, which the
/// agent cannot write another way.
const ASK_USER_TO_CORRECT: &str = "Ask the user to correct the line in rules.md by hand.";
/// Starts each rule's line in `rules.md`. `hub rules` and its commands show
/// and take a rule's text without it.
const RULE_START: &str = "- ";
/// The tool name pdev finds the adapter `hub approval` by.
const RULES_TOOL: &str = "hub-rules";
/// Goes before the tool's name, and asks again after a run that failed and
/// changed nothing.
const RETRY_OPTION: &str = "--retry";
/// The path `request` reads its own standard input by, in place of a file.
const STANDARD_INPUT: &str = "/dev/stdin";
/// How long pdev lets a request wait for the user. An ask whose request ID
/// is not known yet is kept this long, counted from the ask.
const WAITING_KEPT: SignedDuration = SignedDuration::from_hours(4);
/// How many characters the token of one ask has.
const ASK_TOKEN_LENGTH: usize = 16;
/// Starts the line that `hub approval run` prints after its write. A rules
/// command takes only an exit 0 with this line for a written change.
const APPROVED_START: &str = "approved; ";
/// Part of the line `request` prints when its phone question failed.
const PHONE_FAILED: &str = "the phone question failed";
/// Part of the line `request` prints for a tool with no registry file.
const NOT_REGISTERED: &str = "no approval adapter is registered";

/// The next steps that end a refusal, in the words of whoever asked for the
/// change.
struct NextSteps {
    /// For a folder that is no hub's run folder.
    name_run_folder: &'static str,
    /// For after the user or the agent fixed what the refusal names.
    ask_again: &'static str,
}

/// For a change that came through pdev's `request`.
const REQUEST_STEPS: NextSteps = NextSteps {
    name_run_folder: "Run request in the hub's run folder.",
    ask_again: "Then file the request again.",
};
/// For a change that `hub rules add`, `change`, `end` or `import` asks for.
const COMMAND_STEPS: NextSteps = NextSteps {
    name_run_folder: "Name the hub's run folder with --run.",
    ask_again: "Then run this command again.",
};
/// For the old run folder that `hub rules import RUN` copies rules from.
const OLD_RUN_STEPS: NextSteps = NextSteps {
    name_run_folder: "Name an old hub's run folder after hub rules import.",
    ask_again: "Then run this command again.",
};
/// For a change of those commands whose write failed after the user's yes.
/// A plain rerun reads the saved failure again, so only `--retry` asks again.
const RETRY_STEPS: NextSteps = NextSteps {
    name_run_folder: "Name the hub's run folder with --run.",
    ask_again: "Then run this command with --retry, which asks the user again.",
};
/// Ends the refusal of a `remove` or `adopt` line that is no rule, such as a
/// heading.
const LIST_ONLY_RULES: &str =
    "List only rules in the request. Ask the user to edit any other line of rules.md by hand.";

/// The end tag at the end of a rule, such as `(until: never)`.
static END_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(until: ([^()]+)\)\s*$").unwrap());
/// A pull request end, such as `pr owner/name#39 merged`.
static PR_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^pr ([\w.-]+/[\w.-]+)#([0-9]+) merged$").unwrap());
/// A card end, such as `card DEMO-KB-007 done`.
static CARD_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^card (\S+) done$").unwrap());
/// A request's ID as pdev prints it, the 64 hex digits of a SHA-256.
static REQUEST_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[0-9a-f]{64}\b").unwrap());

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

/// The lines of one change. Hub compares and writes each line byte for byte.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RuleLines {
    add: Vec<String>,
    /// Lines to take out of `rules.md`, which must hold each one once.
    remove: Vec<String>,
    /// Lines in `rules.md` to record as approved.
    adopt: Vec<String>,
}

/// The request file as prepare reads it, which holds the lists of
/// `RuleLines` and may hold the token of one ask.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RequestFile {
    add: Vec<String>,
    remove: Vec<String>,
    adopt: Vec<String>,
    /// A token that `hub rules add`, `change` and `end` make for each new
    /// ask. `request` finds a saved request by the file's bytes, so the token
    /// keeps a new ask from reading the result of an earlier one for the same
    /// lines. Prepare checks its form and leaves it out of the card and the
    /// payload.
    #[serde(skip_serializing_if = "Option::is_none")]
    ask: Option<String>,
}

impl RequestFile {
    /// Returns the lines without the token, as the card and the payload
    /// hold them.
    fn to_lines(&self) -> RuleLines {
        RuleLines {
            add: self.add.clone(),
            remove: self.remove.clone(),
            adopt: self.adopt.clone(),
        }
    }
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
    /// The old run folder that `hub rules import RUN` copied the approval
    /// from. The user gave it there and was not asked in this run.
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
    input: RequestFile,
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
/// per rule it could not check. Each live rule gets its number, counted
/// from 1 in file order, in place of its `- `. With `prune`, it moves the ended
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
        let mut number = 0;
        for line in &sorted.kept {
            match line.strip_prefix(RULE_START) {
                Some(text) => {
                    number += 1;
                    lines.push(format!("{number}. {text}"));
                }
                None => lines.push(line.clone()),
            }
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

/// One command that asks the user to change a rule. A `number` is the
/// rule's number in the list that `hub rules` prints.
pub enum RuleChange {
    Add {
        rule: String,
    },
    /// Takes rule `number` out and appends `rule`.
    Replace {
        number: usize,
        rule: String,
    },
    End {
        number: usize,
    },
    /// Changes no line of `rules.md`. It asks the user to approve every
    /// rule there that has no hash in `rules-approved.json`, such as one
    /// written by hand.
    Import,
}

impl RuleChange {
    /// Returns the command's words after `hub rules`, such as `end 2`. A
    /// rerun finds its earlier ask by them.
    fn to_command_words(&self) -> String {
        match self {
            RuleChange::Add { rule } => format!("add {rule}"),
            RuleChange::Replace { number, rule } => format!("change {number} {rule}"),
            RuleChange::End { number } => format!("end {number}"),
            RuleChange::Import => "import".to_owned(),
        }
    }

    /// Returns the number the command names a rule by, or `None` for `add`
    /// and `import`.
    fn find_rule_number(&self) -> Option<usize> {
        match self {
            RuleChange::Add { .. } | RuleChange::Import => None,
            RuleChange::Replace { number, .. } | RuleChange::End { number } => Some(*number),
        }
    }

    /// Returns the action the approval program files the command under.
    fn to_approval_action(&self) -> ApprovalAction {
        match self {
            RuleChange::Add { .. } => ApprovalAction::Add,
            RuleChange::Replace { .. } => ApprovalAction::Change,
            RuleChange::End { .. } => ApprovalAction::End,
            RuleChange::Import => ApprovalAction::Adopt,
        }
    }

    /// Says what the user's yes does, for an agent that waits for it.
    fn describe_yes_effect(&self) -> &'static str {
        match self {
            RuleChange::Import => "The rules count as approved once the user says yes.",
            _ => "The rule changes once the user says yes.",
        }
    }
}

/// How a command reaches pdev's `request`, the program that asks the user
/// and runs `hub approval` after a yes.
pub struct ApprovalProgram<'a> {
    pub program: &'a Path,
    /// Asks again after a run that failed and changed nothing.
    pub retry: bool,
}

/// The contents of `rules-waiting.json`. Each ask is kept as JSON, so one
/// ask of another form is dropped without hiding the rest.
#[derive(Default, Serialize, Deserialize)]
struct WaitingFile {
    #[serde(default)]
    asks: Vec<Value>,
}

/// One ask of a rules command whose last answer has not been read. A rerun
/// of the same words by the same agent hands `filed` over again, so it reads
/// the answer of this ask and looks no number up again.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitingAsk {
    /// The run folder the ask is for, with every link resolved.
    folder: String,
    /// The agent name Herdr gives the session that asked, or `None` when
    /// hub could not find it.
    asker: Option<String>,
    /// The command's words, as `RuleChange::to_command_words` gives them.
    words: String,
    asked: Timestamp,
    /// The text handed to the approval program, which finds the request
    /// again by these bytes. It holds the lines and the token of the ask.
    filed: String,
    /// The request's ID, once the approval program named it.
    request: Option<String>,
}

/// The asks read from `rules-waiting.json` for one run folder.
struct ReadAsks {
    asks: Vec<WaitingAsk>,
    /// The file held an ask of another form or for another folder.
    has_dropped: bool,
}

/// What one run of a rules command hands to the approval program.
struct Ask {
    entry: WaitingAsk,
    /// The lines and the token in `entry.filed`.
    file: RequestFile,
    /// What the agent reads before the answer, such as `rule 2 is: ...`.
    shown: Vec<String>,
}

/// Why hub's own check refuses an ask now.
struct AskRefusal {
    /// What is wrong and the next step, in the words of a rules command.
    reason: String,
    /// The rule the ask takes out is no longer in `rules.md`, so the ask can
    /// never be written.
    has_rule_left: bool,
}

/// What the approval program left when it ended.
struct ProgramResult {
    /// `None` when a signal stopped the program.
    code: Option<i32>,
    /// Its standard output, which after a yes holds the line that
    /// `hub approval run` printed.
    printed: String,
    /// Its standard error, worded for a caller that ran it by hand.
    complaint: String,
}

/// What became of an ask, as the approval program's exit tells it.
enum Answer {
    /// The user said yes and the change is written. Holds the lines to print.
    Approved(Vec<String>),
    Waiting,
    Declined,
    /// The user said yes, and the write failed and changed no file.
    WriteFailed,
    /// The write was cut off, so files may be half changed.
    Interrupted,
    /// The approval program's own run of `hub approval prepare` refused.
    Refused,
    /// The program failed, was stopped, or gave no result hub knows. Holds
    /// hub's exit code and the next step.
    Failed(u8, String),
}

/// Reads the number an agent typed for `change N` or `end N`.
///
/// # Errors
/// Returns `HubError::Usage` with the count of live rules for text that is
/// no whole number.
pub fn parse_rule_number(
    tools: &Tools<'_>,
    run: &RunFolder,
    typed: &str,
    today: Date,
) -> Result<usize, HubError> {
    if let Ok(number) = typed.parse() {
        return Ok(number);
    }
    let sorted = sort_rules(&run.read_optional_file("rules.md")?, tools, today);
    Err(HubError::Usage(format!(
        "'{}' is not a rule's number. N is a number from the list that hub rules \
         prints, which has {} live rules now, numbered from 1. Run hub rules to read \
         the numbers.",
        replace_refused_characters(typed),
        sorted.live_count
    )))
}

/// Asks the user to add, change or end a rule, and prints the answer. The
/// rule changes only when the user says yes, and `hub approval` writes it.
/// A `change` or `end` first prints the rule its number names.
///
/// Each new ask is its own request to the user. A rerun of the same words by
/// the same agent reads the answer of its earlier ask until that answer is
/// read, so it never means the rule that got the number since.
///
/// # Errors
/// Returns `HubError::Usage`, and asks the user nothing, for a number with
/// no live rule, a rule's text of the wrong form, each change that
/// `hub approval prepare` would refuse, and `--retry` with no ask to retry.
/// Returns `HubError::Exited` with the next step when the answer is not a
/// yes that was written.
pub fn run_rule_change(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    approval: &ApprovalProgram<'_>,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let run =
        &open_hub_folder(run.path(), tools.runs_folder, &COMMAND_STEPS).map_err(HubError::Usage)?;
    check_files_are_plain(run, &COMMAND_FILES, &COMMAND_STEPS).map_err(HubError::Usage)?;
    let Some(ask) = find_or_store_ask(tools, run, change, approval.retry, now)? else {
        return Ok(Outcome::from_line(
            "no rule in rules.md lacks the user's approval, so nothing was asked",
        ));
    };
    // These lines must come before the answer, which the approval program
    // may take 90 seconds to bring.
    for line in &ask.shown {
        println!("{line}");
    }
    let _ = std::io::stdout().flush();
    let action = change.to_approval_action();
    let result = send_ask_to_program(approval, run, action, &ask.entry.filed)?;
    let request_id = find_request_id(&result.complaint);
    let today = now.date();
    let exit_with = |code, next_step| Err(HubError::Exited { code, next_step });
    // An ask is forgotten once its last answer is read. After that, the same
    // words are a new ask.
    let (outcome, is_last_answer) = match read_program_answer(&result) {
        Answer::Approved(mut lines) => {
            if change.find_rule_number().is_some() {
                lines.push(
                    "The numbers of other rules may have changed. Run hub rules to read them."
                        .to_owned(),
                );
            }
            // The program's line counts lines in the words of its own
            // actions, so `import` says the same in its own.
            if matches!(change, RuleChange::Import) {
                lines = vec![format!(
                    "{APPROVED_START}{} rules of rules.md now have the user's approval",
                    ask.file.adopt.len()
                )];
            }
            (Ok(Outcome { lines }), true)
        }
        Answer::Waiting => {
            let reaches_user = can_question_reach_user(tools, run, action, &ask.file, &result);
            let next_step = describe_wait(
                change.describe_yes_effect(),
                reaches_user,
                request_id.as_deref(),
            );
            (exit_with(3, next_step), false)
        }
        Answer::Declined => (
            exit_with(
                4,
                "the user said no, so no rule changed. The same words now ask anew, so \
                 run the command again only when the user asks for the change."
                    .to_owned(),
            ),
            true,
        ),
        Answer::WriteFailed => {
            let refusal = find_ask_refusal(tools, run, action, &ask.file, &RETRY_STEPS, today);
            let has_rule_left = refusal.as_ref().is_some_and(|found| found.has_rule_left);
            let next_step = describe_failed_write(refusal, &result.printed);
            (exit_with(5, next_step), has_rule_left)
        }
        Answer::Interrupted => (
            exit_with(
                6,
                "the write was cut off, so rules.md may be half changed. Ask the user to \
                 check rules.md and rules-approved.json by hand."
                    .to_owned(),
            ),
            true,
        ),
        Answer::Refused => {
            let refusal = find_ask_refusal(tools, run, action, &ask.file, &COMMAND_STEPS, today);
            let next_step = describe_program_refusal(refusal, &result.complaint);
            (exit_with(2, next_step), true)
        }
        Answer::Failed(code, next_step) => (exit_with(code, next_step), false),
    };
    let saved = update_waiting_ask(run, &ask.entry, is_last_answer, request_id);
    // The answer matters more than a failed write of the waiting file, which
    // only makes a rerun read the same answer again.
    let lines = outcome?;
    saved.map(|()| lines)
}

/// Why `hub rules import RUN` copied or left out each line of the old run's
/// `rules.md`, as counts for its output.
#[derive(Default)]
struct CopyCounts {
    copied: usize,
    /// Rules this run already held with an approval.
    held: usize,
    /// Rules that this run's `rules-archive.md` holds, which ended here or
    /// which the user changed to other words here.
    taken_out: usize,
    unapproved: usize,
    ended: usize,
    /// Second copies of a rule the old `rules.md` holds more than once.
    repeated: usize,
    /// Lines that are no rules, such as a heading.
    other_lines: usize,
    /// Approved rules a card cannot show, with refused characters replaced.
    unshowable: Vec<String>,
}

/// Copies each live rule the user approved in the old run folder at `old`
/// into the run folder `new`, and asks the user nothing. Each copied
/// approval gets a `from` field that names the old folder. The output counts
/// the copied rules and the ones left out, with the reason for each kind.
///
/// One rule is left out, and the rest are copied, when it has no approval,
/// has ended, is a second copy, or has a form that `hub approval` refuses,
/// which no approval could have covered. A rule that `rules-archive.md` of
/// `new` holds is left out too. The user of this run ended it or changed it
/// to other words, and that later answer wins over the old approval.
///
/// # Errors
/// Returns `HubError::Usage`, and copies nothing, when either folder is one
/// that `hub approval` would refuse to change, when both are one folder, or
/// when `rules-approved.json` of either does not parse.
pub fn copy_approved_rules(
    tools: &Tools<'_>,
    old: &Path,
    new: &RunFolder,
    today: Date,
) -> Result<Outcome, HubError> {
    let old = open_hub_folder(old, tools.runs_folder, &OLD_RUN_STEPS).map_err(HubError::Usage)?;
    check_files_are_plain(&old, &CHANGE_FILES, &OLD_RUN_STEPS).map_err(HubError::Usage)?;
    let new =
        open_hub_folder(new.path(), tools.runs_folder, &COMMAND_STEPS).map_err(HubError::Usage)?;
    check_files_are_plain(&new, &CHANGE_FILES, &COMMAND_STEPS).map_err(HubError::Usage)?;
    // Locking one folder twice would wait on its own lock forever.
    if old.path() == new.path() {
        return Err(HubError::Usage(
            "RUN names this run's own folder, which has no rules to copy to itself. Name \
             an old hub's run folder, or leave RUN out to ask the user to approve this \
             run's rules."
                .to_owned(),
        ));
    }
    let _old_lock = take_file_lock(&old.path().join(RULES_LOCK))?;
    let _new_lock = take_file_lock(&new.path().join(RULES_LOCK))?;
    let old_text = old.read_optional_file("rules.md")?;
    let sorted = sort_rules(&old_text, tools, today);
    let old_approved = read_approvals_for_import(&old)?;
    let mut new_text = new.read_optional_file("rules.md")?;
    let mut new_approved = read_approvals_for_import(&new)?;
    let new_archive = new.read_optional_file(ARCHIVE_FILE)?;
    let from = old.path().display().to_string();
    let mut counts = CopyCounts {
        ended: sorted.ended.len(),
        ..CopyCounts::default()
    };
    let mut seen = BTreeSet::new();
    for line in &sorted.kept {
        if !line.starts_with(RULE_START) {
            counts.other_lines += usize::from(!line.trim().is_empty());
            continue;
        }
        if !seen.insert(line.as_str()) {
            counts.repeated += 1;
            continue;
        }
        let hash = hash_line(line);
        let Some(approval) = old_approved.lines.get(&hash) else {
            counts.unapproved += 1;
            continue;
        };
        let one_line = RuleLines {
            adopt: vec![line.clone()],
            ..RuleLines::default()
        };
        if check_line_forms(&one_line, &OLD_RUN_STEPS).is_err() {
            counts.unshowable.push(replace_refused_characters(line));
            continue;
        }
        let has_line = count_line_copies(&new_text, line) > 0;
        let has_hash = new_approved.lines.contains_key(&hash);
        if has_line && has_hash {
            counts.held += 1;
            continue;
        }
        // This comes after the test above, so a rule the user approved again
        // with `hub rules add` counts as held.
        let was_taken_out = count_line_copies(&new_archive, line) > 0;
        if was_taken_out {
            counts.taken_out += 1;
            continue;
        }
        // This run may hold the line with no hash, such as one copied by
        // hand, or only its hash. Only the part it lacks is added.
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
        counts.copied += 1;
    }
    if counts.copied > 0 {
        // The rules come first, so a failure between the two writes leaves
        // a rule with no approval, never an approval the user did not give.
        write_file_whole(&new.path().join("rules.md"), &new_text)?;
        write_approved_lines(&new, &new_approved)?;
    }
    Ok(Outcome {
        lines: describe_copy(&counts, &format_where_row(old.path())),
    })
}

/// Returns the output of `hub rules import RUN`. The first line counts the
/// copied rules, and one line follows for each reason a line was left out.
/// `old_rules` names the old run's file, such as `herdr-hub.c1a/rules.md`.
fn describe_copy(counts: &CopyCounts, old_rules: &str) -> Vec<String> {
    let mut lines = vec![format!(
        "copied {} approved live rules from {old_rules}; the user was not asked",
        counts.copied
    )];
    let left_out = [
        (
            counts.held,
            "rules that this run holds with an approval already",
        ),
        (
            counts.unapproved,
            "rules that the user did not approve there. To keep one, run hub rules add \
             with its text, which asks the user.",
        ),
        (counts.ended, "rules that ended"),
        (
            counts.taken_out,
            "rules that rules-archive.md of this run holds, since they ended here or \
             the user changed them here. To bring one back, run hub rules add with its \
             text, which asks the user.",
        ),
        (counts.repeated, "lines that repeat a rule above them"),
        (
            counts.other_lines,
            "lines that are no rules, such as a heading",
        ),
    ];
    for (count, reason) in left_out {
        if count > 0 {
            lines.push(format!("left out {count} {reason}"));
        }
    }
    for line in &counts.unshowable {
        lines.push(format!(
            "left out '{line}', which a card cannot show, since it holds a character \
             outside plain ASCII or ends in a space. Ask the user to correct the line in \
             {old_rules} by hand. Then run this command again."
        ));
    }
    lines
}

/// Returns the agent name Herdr gives the session that runs this command, as
/// `hub report` finds it, or `None` outside Herdr and when Herdr fails.
fn find_asker_name(tools: &Tools<'_>) -> Option<String> {
    let agent = facts::find_own_agent(tools, tools.own_session).ok()?;
    Some(agent.name).filter(|name| !name.is_empty())
}

/// Returns the ask this run hands over. That is the waiting ask of the same
/// words and agent, or a new one, which is checked and stored before the
/// user is asked, so a rerun finds it even after this run is killed. The
/// rules lock is held throughout, so two runs never store one ask twice.
/// Returns `None` when `import` finds no rule to ask about.
fn find_or_store_ask(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    retry: bool,
    now: &Zoned,
) -> Result<Option<Ask>, HubError> {
    // Herdr is asked before the lock is taken, so a slow answer holds up no
    // other command.
    let asker = find_asker_name(tools);
    let _lock = take_file_lock(&run.path().join(RULES_LOCK))?;
    let read = read_waiting_asks(run)?;
    let mut asks = read.asks.clone();
    asks.retain(|ask| !is_request_gone(tools, ask, now.timestamp()));
    let words = change.to_command_words();
    let earlier = asks
        .iter()
        .find(|ask| ask.asker == asker && ask.words == words)
        .cloned()
        .map(|entry| (read_filed_lines(change, &entry.filed), entry));
    let ask = match earlier {
        // Nothing is checked again here. After a yes the lines no longer
        // fit `rules.md`, and the approval program checks them itself
        // before it asks the user again for `--retry`.
        Some((Some(file), entry)) => Ok(Some(Ask {
            shown: describe_earlier_ask(tools, run, change, &file, now.date()),
            entry,
            file,
        })),
        // Lines that do not fit the words were not stored by this command,
        // so the ask is dropped and the words ask anew.
        Some((None, entry)) => {
            asks.retain(|ask| *ask != entry);
            make_new_ask(tools, run, change, asker, words, retry, now)
        }
        None => make_new_ask(tools, run, change, asker, words, retry, now),
    };
    if let Ok(Some(ask)) = &ask {
        let is_new = !asks.contains(&ask.entry);
        if is_new {
            asks.push(ask.entry.clone());
        }
    }
    let has_changed = read.has_dropped || asks != read.asks;
    if has_changed {
        write_waiting_asks(run, &asks)?;
    }
    ask
}

/// Builds and checks a new ask for the rule the command names today, with a
/// new token. `--retry` makes no new ask, since it only asks again. Returns
/// `None` for an `import` when every rule has an approval.
fn make_new_ask(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    asker: Option<String>,
    words: String,
    retry: bool,
    now: &Zoned,
) -> Result<Option<Ask>, HubError> {
    let is_import = matches!(change, RuleChange::Import);
    if retry {
        let no_earlier_ask = "this command has no earlier ask to ask again, and --retry \
                              only asks again after exit 5.";
        let next_step = if is_import {
            "Run hub rules import without --retry, which asks anew about each rule that \
             has no approval now."
        } else {
            "Run hub rules to read the numbers as they are now, then run the command \
             without --retry to ask anew."
        };
        return Err(HubError::Usage(format!("{no_earlier_ask} {next_step}")));
    }
    let mut file = build_request_file(tools, run, change, now.date())?;
    let has_no_rule_to_approve = file.adopt.is_empty();
    if is_import && has_no_rule_to_approve {
        return Ok(None);
    }
    file.ask = Some(make_ask_token()?);
    let action = change.to_approval_action();
    check_before_asking(tools, run, action, &file, &COMMAND_STEPS, now.date())
        .map_err(HubError::Usage)?;
    let named_rule = change.find_rule_number().zip(file.remove.first());
    let shown = named_rule
        .map(|(number, line)| format!("rule {number} is: {}", strip_rule_start(line)))
        .into_iter()
        .chain(describe_import_ask(&file))
        .collect();
    let entry = WaitingAsk {
        folder: run.path().to_string_lossy().into_owned(),
        asker,
        words,
        asked: now.timestamp(),
        filed: serde_json::to_string(&file).expect("lists of text always serialize"),
        request: None,
    };
    Ok(Some(Ask { entry, file, shown }))
}

/// Says how many rules an `import` asks the user to approve, before the
/// answer is read. Returns `None` for the ask of another command.
fn describe_import_ask(file: &RequestFile) -> Option<String> {
    let count = file.adopt.len();
    (count > 0).then(|| {
        format!("asks the user to approve {count} rules that rules.md holds with no approval")
    })
}

/// Reads `rules-approved.json` for `hub rules import`, which asks and copies
/// by what that file says.
///
/// # Errors
/// Returns `HubError::Usage` with a next step for a file that does not
/// parse, where `read_approved_lines` gives only the parser's reason.
fn read_approvals_for_import(run: &RunFolder) -> Result<ApprovedLines, HubError> {
    read_approved_lines(run).map_err(|error| {
        let failure_kind = match &error {
            HubError::File { source, .. } => Some(source.kind()),
            _ => None,
        };
        // Serde gives these kinds for text that is no JSON, or not this
        // file's JSON.
        let is_unparsed = matches!(
            failure_kind,
            Some(io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof)
        );
        if !is_unparsed {
            return error;
        }
        let folder_name = run.path().file_name().unwrap_or_default().to_string_lossy();
        HubError::Usage(format!(
            "{APPROVED_LINES_FILE} in {folder_name} is damaged, so hub cannot tell which \
             rules the user approved there. Nothing was asked and nothing was copied. Ask \
             the user to repair that file by hand, or to delete it, which leaves every \
             rule of that folder with no approval. Then run this command again."
        ))
    })
}

/// Returns each rule of `rules.md` that has no hash in `rules-approved.json`,
/// once and in file order. An ended rule counts too, since it stays in
/// `rules.md` until a prune.
fn find_unapproved_rules(run: &RunFolder) -> Result<Vec<String>, HubError> {
    let text = run.read_optional_file("rules.md")?;
    let approved = read_approvals_for_import(run)?;
    let mut unapproved: Vec<String> = Vec::new();
    for line in text.lines().filter(|line| line.starts_with(RULE_START)) {
        let is_approved = approved.lines.contains_key(&hash_line(line));
        let is_listed = unapproved.iter().any(|seen| seen == line);
        if !is_approved && !is_listed {
            unapproved.push(line.to_owned());
        }
    }
    Ok(unapproved)
}

/// Builds the lines a command asks about. A number is looked up in the live
/// rules as `hub rules` numbers them today.
fn build_request_file(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    today: Date,
) -> Result<RequestFile, HubError> {
    let mut file = RequestFile::default();
    match change {
        RuleChange::Add { rule } => file.add.push(format_rule_line(rule)?),
        RuleChange::Replace { number, rule } => {
            let new_line = format_rule_line(rule)?;
            let old_line = find_live_rule(tools, run, *number, today)?;
            if old_line == new_line {
                return Err(HubError::Usage(format!(
                    "rule {number} already reads that, so there is nothing to change. \
                     Run hub rules to read the rules as they are."
                )));
            }
            file.remove.push(old_line);
            file.add.push(new_line);
        }
        RuleChange::End { number } => {
            file.remove
                .push(find_live_rule(tools, run, *number, today)?);
        }
        RuleChange::Import => file.adopt = find_unapproved_rules(run)?,
    }
    Ok(file)
}

/// Returns the line of `rules.md` for a rule's text as the agent typed it.
/// The text holds no leading `- ` and no leading space, and may end in a tag.
fn format_rule_line(rule: &str) -> Result<String, HubError> {
    let has_rule_start = rule.starts_with(RULE_START);
    let has_leading_space = rule.starts_with(' ');
    let is_blank = rule.trim().is_empty();
    if has_rule_start || has_leading_space || is_blank {
        return Err(HubError::Usage(
            "write the rule's text with no leading '- ' and no leading space, as in \
             hub rules add \"keep app logs for a day\""
                .to_owned(),
        ));
    }
    Ok(format!("{RULE_START}{rule}"))
}

/// Returns a rule's text as `hub rules` shows it, without the `- ` of its line.
fn strip_rule_start(line: &str) -> &str {
    line.strip_prefix(RULE_START).unwrap_or(line)
}

/// Returns the line of the live rule that `hub rules` prints with `number`.
fn find_live_rule(
    tools: &Tools<'_>,
    run: &RunFolder,
    number: usize,
    today: Date,
) -> Result<String, HubError> {
    let sorted = sort_rules(&run.read_optional_file("rules.md")?, tools, today);
    let mut live_rules = sorted
        .kept
        .into_iter()
        .filter(|line| line.starts_with(RULE_START));
    let found = number
        .checked_sub(1)
        .and_then(|index| live_rules.nth(index));
    found.ok_or_else(|| {
        HubError::Usage(format!(
            "no live rule {number}. hub rules lists {} live rules, numbered from 1. \
             Run hub rules to read the numbers.",
            sorted.live_count
        ))
    })
}

/// Returns a new token for one ask, `ASK_TOKEN_LENGTH` hex digits from the
/// system's random numbers. It makes the bytes of each ask differ, so the
/// approval program never answers a new ask with an earlier ask's result.
fn make_ask_token() -> Result<String, HubError> {
    let source = Path::new("/dev/urandom");
    let mut bytes = [0_u8; ASK_TOKEN_LENGTH / 2];
    File::open(source)
        .and_then(|mut random| random.read_exact(&mut bytes))
        .map_err(|error| HubError::File {
            path: source.to_owned(),
            source: error,
        })?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Runs the checks of `hub approval prepare` on a change before the user is
/// asked, so each refusal ends with a next step for a `hub rules` command.
fn check_before_asking(
    tools: &Tools<'_>,
    run: &RunFolder,
    action: ApprovalAction,
    file: &RequestFile,
    steps: &NextSteps,
    today: Date,
) -> Result<(), String> {
    let text = run
        .read_optional_file("rules.md")
        .map_err(|error| error.to_string())?;
    for line in &file.add {
        check_rule_is_new(tools, &text, line, today)?;
    }
    let call_text = json!({
        "protocol": 1,
        "action": action.as_str(),
        "directory": run.path(),
        "input": file,
    })
    .to_string();
    let call: AdapterCall =
        serde_json::from_str(&call_text).expect("a call built here always parses");
    prepare_rule_change(&call, &call_text, tools.runs_folder, steps).map(|_| ())
}

/// Refuses to add a line that `rules.md` holds, and says whether that rule
/// is live or ended, since the next step differs.
fn check_rule_is_new(tools: &Tools<'_>, text: &str, line: &str, today: Date) -> Result<(), String> {
    if count_line_copies(text, line) == 0 {
        return Ok(());
    }
    let rule = replace_refused_characters(strip_rule_start(line));
    let sorted = sort_rules(text, tools, today);
    let live_rules = sorted
        .kept
        .iter()
        .filter(|kept| kept.starts_with(RULE_START));
    let live_number = live_rules
        .zip(1..)
        .find_map(|(kept, number): (_, usize)| (kept == line).then_some(number));
    Err(match live_number {
        Some(number) => format!(
            "rules.md already holds '{rule}' as live rule {number}, so there is nothing \
             to add. To reword it, run hub rules change {number} with the new text."
        ),
        None => format!(
            "rules.md already holds '{rule}' as a rule that ended and is not pruned \
             yet, so hub rules does not list it. To make it live again, add it with \
             another end tag or with none."
        ),
    })
}

/// Returns why hub's own check would refuse the ask now, or `None` when it
/// would not. It words a failed write and a refusal by the approval program
/// for the agent, since `rules.md` may have changed after the first check.
fn find_ask_refusal(
    tools: &Tools<'_>,
    run: &RunFolder,
    action: ApprovalAction,
    file: &RequestFile,
    steps: &NextSteps,
    today: Date,
) -> Option<AskRefusal> {
    let text = run.read_optional_file("rules.md").unwrap_or_default();
    let left = file
        .remove
        .iter()
        .find(|line| count_line_copies(&text, line) == 0);
    if let Some(line) = left {
        return Some(AskRefusal {
            reason: format!(
                "the rule '{}' is no longer in rules.md, so nothing was ended or \
                 changed. Run hub rules, and name the rule again by its new number if \
                 you still want the change.",
                replace_refused_characters(strip_rule_start(line))
            ),
            has_rule_left: true,
        });
    }
    let unlisted = file
        .adopt
        .iter()
        .find(|line| count_line_copies(&text, line) == 0);
    if let Some(line) = unlisted {
        return Some(AskRefusal {
            reason: format!(
                "the rule '{}' is no longer in rules.md, so no approval was recorded. \
                 Run hub rules import again without --retry, which asks about the rules \
                 that rules.md holds now.",
                replace_refused_characters(strip_rule_start(line))
            ),
            has_rule_left: true,
        });
    }
    let refused = check_before_asking(tools, run, action, file, steps, today).err()?;
    Some(AskRefusal {
        reason: refused,
        has_rule_left: false,
    })
}

/// Returns the lines of an earlier ask, or `None` when they do not fit the
/// command's words, as after an edit of `rules-waiting.json` by hand.
fn read_filed_lines(change: &RuleChange, filed: &str) -> Option<RequestFile> {
    let raw: Value = serde_json::from_str(filed).ok()?;
    // Serde also reads a list as a struct's fields in order.
    if !raw.is_object() {
        return None;
    }
    let file: RequestFile = serde_json::from_value(raw).ok()?;
    check_ask_token(file.ask.as_deref()?).ok()?;
    let lines = file.to_lines();
    check_payload_shape(change.to_approval_action(), &lines).ok()?;
    check_line_forms(&lines, &COMMAND_STEPS).ok()?;
    let typed_line = match change {
        RuleChange::Add { rule } | RuleChange::Replace { rule, .. } => {
            Some(format_rule_line(rule).ok()?)
        }
        RuleChange::End { .. } | RuleChange::Import => None,
    };
    let fits_words = file.add.first() == typed_line.as_ref();
    let is_one_change = file.add.len() <= 1 && file.remove.len() <= 1;
    (fits_words && is_one_change).then_some(file)
}

/// Says which rule an earlier ask was about, before its answer is read. When
/// the number names another rule by now, it says both, so the agent does not
/// take the answer for the rule that holds the number now.
fn describe_earlier_ask(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    file: &RequestFile,
    today: Date,
) -> Vec<String> {
    let named_rule = change.find_rule_number().zip(file.remove.first());
    let Some((number, asked_line)) = named_rule else {
        return describe_import_ask(file).into_iter().collect();
    };
    let asked_rule = strip_rule_start(asked_line);
    let line_now = find_live_rule(tools, run, number, today).ok();
    let first_line =
        format!("this reads the answer to your earlier ask about the rule: {asked_rule}");
    match line_now {
        Some(line) if line == *asked_line => vec![format!("rule {number} is: {asked_rule}")],
        Some(line) => vec![
            first_line,
            format!(
                "rule {number} is now another rule: {}",
                strip_rule_start(&line)
            ),
        ],
        None => vec![
            first_line,
            format!("no live rule has the number {number} now"),
        ],
    }
}

/// Runs `request [--retry] hub-rules ACTION /dev/stdin` in the run folder
/// and writes `filed` to its standard input. `request` reads that path as
/// its file, so no file with the change is left in the run folder, even when
/// this command is killed. `request` finds an earlier request by the action,
/// these bytes and the folder it runs in.
///
/// # Errors
/// Returns `HubError::Exited` with code 1 when the program cannot start.
fn send_ask_to_program(
    approval: &ApprovalProgram<'_>,
    run: &RunFolder,
    action: ApprovalAction,
    filed: &str,
) -> Result<ProgramResult, HubError> {
    let mut command = Command::new(approval.program);
    // `request` takes `--retry` only before the tool's name.
    if approval.retry {
        command.arg(RETRY_OPTION);
    }
    let started = command
        .args([RULES_TOOL, action.as_str(), STANDARD_INPUT])
        .current_dir(run.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let output = started.and_then(|mut child| {
        // A program that ends without reading fails this write, and its exit
        // code then says what happened.
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(filed.as_bytes());
        }
        child.wait_with_output()
    });
    let output = output.map_err(|source| {
        let is_missing = source.kind() == io::ErrorKind::NotFound;
        let what = if is_missing {
            "the approval program is not installed".to_owned()
        } else {
            format!("the approval program cannot start ({})", source.kind())
        };
        HubError::Exited {
            code: 1,
            next_step: format!(
                "{what}; ask the user to run pde-installer install. Then run this same \
                 command again."
            ),
        }
    })?;
    Ok(ProgramResult {
        code: output.status.code(),
        printed: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        complaint: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Tells what became of the ask from the program's exit. Exit 0 counts as a
/// yes only with the line `hub approval run` prints after its write, so
/// another program at the same path never reads as a written change.
fn read_program_answer(result: &ProgramResult) -> Answer {
    let has_written_line = result.printed.starts_with(APPROVED_START);
    match result.code {
        None => Answer::Failed(
            1,
            "the approval program was stopped before it answered, so hub cannot tell \
             whether the user was asked. No answer was read. Run this same command \
             again to read it."
                .to_owned(),
        ),
        Some(0) if has_written_line => {
            Answer::Approved(result.printed.lines().map(str::to_owned).collect())
        }
        Some(0) => Answer::Failed(
            1,
            "the approval program ended without the result of the change, so nothing \
             says that a rule changed. Run hub rules to read the rules as they are \
             now, and ask the user to run pde-installer install."
                .to_owned(),
        ),
        Some(2) => Answer::Refused,
        Some(3) => Answer::Waiting,
        Some(4) => Answer::Declined,
        Some(5) => Answer::WriteFailed,
        Some(6) => Answer::Interrupted,
        Some(code) => Answer::Failed(
            u8::try_from(code).unwrap_or(1),
            describe_program_failure(code, &result.complaint),
        ),
    }
}

/// Returns the ID of the request that the approval program named on its
/// standard error, which is the SHA-256 that pdev names the request by.
fn find_request_id(complaint: &str) -> Option<String> {
    REQUEST_ID
        .find(complaint)
        .map(|found| found.as_str().to_owned())
}

/// Tells whether the question can reach the user without a word from the
/// agent. A popup opens only for a command run in Herdr. The phone asks only
/// about one short line, and only when the phone program took the question.
fn can_question_reach_user(
    tools: &Tools<'_>,
    run: &RunFolder,
    action: ApprovalAction,
    file: &RequestFile,
    result: &ProgramResult,
) -> bool {
    let card = build_approval_card(action, &file.to_lines(), run.path());
    let asks_on_phone = card["phone"] == "ask";
    let has_phone_failed = result.complaint.contains(PHONE_FAILED);
    let has_popup = tools.own_pane.is_some();
    has_popup || (asks_on_phone && !has_phone_failed)
}

/// Says what the agent does while the user has not answered. When no
/// question reached the user, it passes on the command the user answers with.
/// `yes_effect` is the sentence on what the user's yes does.
fn describe_wait(yes_effect: &str, reaches_user: bool, request_id: Option<&str>) -> String {
    let wait = format!(
        "the user has not answered yet. {yes_effect} Run this same command again later \
         to read the answer."
    );
    if reaches_user {
        return wait;
    }
    let not_asked = "This command ran outside Herdr, so no popup opened, and no phone \
                     question was sent. So the user does not know yet.";
    match request_id {
        Some(id) => format!(
            "{wait} {not_asked} Tell the user to answer in a terminal with \
             pde-pr-approve {id}. Never run that command yourself, since only the \
             user answers."
        ),
        None => format!(
            "{wait} {not_asked} Tell the user that a change to the hub's rules waits \
             for an answer."
        ),
    }
}

/// Says why a write after a yes failed and what the agent does now.
/// `refusal` is what hub's own check finds wrong now, and `printed` the
/// reason that `hub approval run` saved, which is worded for another caller.
fn describe_failed_write(refusal: Option<AskRefusal>, printed: &str) -> String {
    match refusal {
        Some(refusal) if refusal.has_rule_left => {
            format!("the user said yes, but {}", refusal.reason)
        }
        Some(refusal) => format!(
            "the user said yes, but the write failed and changed no file, because {}",
            refusal.reason
        ),
        None => format!(
            "the user said yes, but the write failed and changed no file. Run hub rules \
             to read the rules as they are now. To ask again, run this command with \
             --retry.{}",
            quote_for_user(printed)
        ),
    }
}

/// Says what the agent does after the approval program's own check refused
/// a change that hub's check allowed a moment before.
fn describe_program_refusal(refusal: Option<AskRefusal>, complaint: &str) -> String {
    match refusal {
        Some(refusal) => refusal.reason,
        None => format!(
            "the approval program refused a change that this hub's own check allows, \
             so the user was not asked and no rule changed. The installed hub may \
             differ from this one. Ask the user to run pde-installer install. Then \
             run this same command again.{}",
            quote_for_user(complaint)
        ),
    }
}

/// Says what the agent does after the approval program failed with an exit
/// code that names no answer.
fn describe_program_failure(code: i32, complaint: &str) -> String {
    if complaint.contains(NOT_REGISTERED) {
        return "the hub's rules are not registered with the approval program, so the \
                user was not asked and no rule changed. Ask the user to run \
                pde-installer install. Then run this same command again."
            .to_owned();
    }
    format!(
        "the approval program failed with exit {code}, and this run changed no rule. \
         Ask the user to run pde-installer install. Then run this same command again.{}",
        quote_for_user(complaint)
    )
}

/// Returns a sentence that passes the program's reason on for the user, or
/// nothing for a reason that names the approval program or its tool name.
/// Such a reason tells its reader to file a request, which no agent does.
fn quote_for_user(reason: &str) -> String {
    let lines: Vec<&str> = reason
        .lines()
        .map(|line| line.strip_prefix("request: ").unwrap_or(line).trim())
        .filter(|line| !line.is_empty())
        .collect();
    let reason = replace_refused_characters(&lines.join(" "));
    let has_no_reason = reason.is_empty();
    let names_program = reason.to_lowercase().contains("request");
    let names_tool = reason.contains(RULES_TOOL);
    if has_no_reason || names_program || names_tool {
        return String::new();
    }
    format!(" If it fails again, give the user this reason: '{reason}'.")
}

/// Tells whether pdev no longer keeps the request of an ask, so no answer
/// can be read for it and the same words ask anew. With the request's ID
/// known, this reads pdev's record, whose four hours count from its last
/// change. Before that, no change can have been read, and a request that
/// still waits ends four hours after the ask.
fn is_request_gone(tools: &Tools<'_>, ask: &WaitingAsk, now: Timestamp) -> bool {
    match &ask.request {
        Some(id) => !tools.requests.is_request_kept(id, now),
        None => now.duration_since(ask.asked) > WAITING_KEPT,
    }
}

/// Reads the asks of this run folder from `rules-waiting.json`. A missing
/// file reads as no ask. An ask of another form, or one stored for another
/// folder, is left out.
///
/// # Errors
/// Returns `HubError::Usage` for a file that is not what hub writes there,
/// since hub then cannot tell which rule an earlier command asked about.
fn read_waiting_asks(run: &RunFolder) -> Result<ReadAsks, HubError> {
    let Some(text) = run.read_file_if_exists(WAITING_FILE)? else {
        return Ok(ReadAsks {
            asks: Vec::new(),
            has_dropped: false,
        });
    };
    let raw = serde_json::from_str::<Value>(&text).ok();
    let file = raw
        .filter(Value::is_object)
        .and_then(|raw| serde_json::from_value::<WaitingFile>(raw).ok());
    let Some(file) = file else {
        return Err(HubError::Usage(format!(
            "{WAITING_FILE} in the run folder is damaged, so hub cannot tell which rule \
             an earlier command asked about. Nothing was asked. Delete that file, run \
             hub rules to read the numbers as they are now, then run this command \
             again, which asks anew."
        )));
    };
    let folder = run.path().to_string_lossy();
    let count_read = file.asks.len();
    let asks: Vec<WaitingAsk> = file
        .asks
        .into_iter()
        .filter_map(|raw| serde_json::from_value::<WaitingAsk>(raw).ok())
        .filter(|ask| ask.folder == folder)
        .collect();
    Ok(ReadAsks {
        has_dropped: asks.len() != count_read,
        asks,
    })
}

/// Replaces `rules-waiting.json` whole. The caller holds the rules lock.
fn write_waiting_asks(run: &RunFolder, asks: &[WaitingAsk]) -> Result<(), HubError> {
    let file = json!({"asks": asks});
    let mut text = serde_json::to_string_pretty(&file).expect("text and times always serialize");
    text.push('\n');
    write_file_whole(&run.path().join(WAITING_FILE), &text)
}

/// Forgets an ask whose last answer was read, or saves the request's ID with
/// one that still waits. It works under the rules lock, so two commands
/// never drop each other's ask.
fn update_waiting_ask(
    run: &RunFolder,
    entry: &WaitingAsk,
    is_last_answer: bool,
    request_id: Option<String>,
) -> Result<(), HubError> {
    let _lock = take_file_lock(&run.path().join(RULES_LOCK))?;
    let read = read_waiting_asks(run)?;
    let mut asks = read.asks.clone();
    // The token makes the filed text of each ask its own.
    let is_this_ask = |ask: &WaitingAsk| ask.filed == entry.filed;
    if is_last_answer {
        asks.retain(|ask| !is_this_ask(ask));
    } else if let Some(ask) = asks.iter_mut().find(|ask| is_this_ask(ask)) {
        ask.request = request_id.or_else(|| ask.request.take());
    }
    let has_changed = read.has_dropped || asks != read.asks;
    if has_changed {
        write_waiting_asks(run, &asks)?;
    }
    Ok(())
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
        AdapterStep::Prepare => prepare_rule_change(&call, call_text, runs_folder, &REQUEST_STEPS)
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
    steps: &NextSteps,
) -> Result<Value, String> {
    let change = check_rule_change(AdapterStep::Prepare, call, call_text, runs_folder, steps)?;
    let text = change
        .run
        .read_optional_file("rules.md")
        .map_err(|error| error.to_string())?;
    check_lines_fit_rules(&change.lines, &text, steps)?;
    let card = build_approval_card(change.action, &change.lines, change.run.path());
    let payload = ApprovedPayload {
        folder: change.run.path().to_string_lossy().into_owned(),
        lines: change.lines,
    };
    Ok(json!({"payload": payload, "card": card}))
}

/// Checks one call's change for prepare and for run alike, in every way that
/// needs no read of `rules.md`. Each `Err` is a refusal that says what is
/// wrong, and ends with the next step in the words of `steps`.
fn check_rule_change(
    step: AdapterStep,
    call: &AdapterCall,
    call_text: &str,
    runs_folder: &Path,
    steps: &NextSteps,
) -> Result<CheckedChange, String> {
    let action: ApprovalAction = call.action.parse()?;
    let (lines, saved_folder) = read_call_lines(step, call, call_text)?;
    check_payload_shape(action, &lines)?;
    check_line_forms(&lines, steps)?;
    let run = open_hub_folder(&call.directory, runs_folder, steps)?;
    let folder_now = run.path().to_string_lossy();
    if let Some(saved_folder) = saved_folder.filter(|saved| *saved != folder_now) {
        return Err(format!(
            "the folder is now {folder_now}, and the card named {}. \
             File the request again.",
            replace_refused_characters(&saved_folder)
        ));
    }
    check_files_are_plain(&run, &CHANGE_FILES, steps)?;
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
            if let Some(token) = &input.ask {
                check_ask_token(token)?;
            }
            Ok((input.to_lines(), None))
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

/// Refuses a token of another form than `make_ask_token` gives. The token
/// is never printed, since it may hold any character.
fn check_ask_token(token: &str) -> Result<(), String> {
    let has_token_length = token.len() == ASK_TOKEN_LENGTH;
    let is_plain = token
        .chars()
        .all(|character| character.is_ascii_alphanumeric());
    if has_token_length && is_plain {
        return Ok(());
    }
    Err(format!(
        "the ask field is not {ASK_TOKEN_LENGTH} ASCII letters and digits. Leave the \
         field out of the request file."
    ))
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
fn check_line_forms(lines: &RuleLines, steps: &NextSteps) -> Result<(), String> {
    let ask_user_to_correct = format!("{ASK_USER_TO_CORRECT} {}", steps.ask_again);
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
                    &ask_user_to_correct
                )
            ));
        }
        if line.ends_with(' ') {
            return Err(format!(
                "'{line}' ends in a space, which a card cannot show. {}",
                origin.pick_fix("Write the line without it.", &ask_user_to_correct)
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
/// and one whose name the card's `where` row cannot show whole.
fn open_hub_folder(
    directory: &Path,
    runs_folder: &Path,
    steps: &NextSteps,
) -> Result<RunFolder, String> {
    let Ok(resolved) = fs::canonicalize(directory) else {
        return Err(format!(
            "no folder at {}. {}",
            replace_refused_characters(&directory.to_string_lossy()),
            steps.name_run_folder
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
             {}/{RUN_PREFIX}*. {}",
            replace_refused_characters(path_text),
            replace_refused_characters(&runs_folder.to_string_lossy()),
            steps.name_run_folder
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

/// Refuses a run folder where one of `files` is a link, which would take a
/// read or a write out of the run folder.
fn check_files_are_plain(run: &RunFolder, files: &[&str], steps: &NextSteps) -> Result<(), String> {
    for name in files {
        let is_link = fs::symlink_metadata(run.path().join(name))
            .is_ok_and(|metadata| metadata.file_type().is_symlink());
        if is_link {
            return Err(format!(
                "{name} in {} is a link. Hub writes only plain files in a run folder. \
                 Replace the link with the file itself. {}",
                run.path().display(),
                steps.ask_again
            ));
        }
    }
    Ok(())
}

/// Refuses lines that the text of `rules.md` cannot take as the card shows
/// them. A remove line must be there once, an adopt line at least once and an
/// add line not at all.
fn check_lines_fit_rules(lines: &RuleLines, text: &str, steps: &NextSteps) -> Result<(), String> {
    let count_copies = |line: &String| count_line_copies(text, line);
    for line in &lines.remove {
        match count_copies(line) {
            0 => return Err(format!("'{line}' is not in rules.md")),
            1 => {}
            count => {
                return Err(format!(
                    "rules.md holds '{line}' {count} times. Ask the user to remove the \
                     extra copies by hand. {}",
                    steps.ask_again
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

/// Returns how many lines of the text of `rules.md` are `line`.
fn count_line_copies(text: &str, line: &str) -> usize {
    text.lines().filter(|kept| *kept == line).count()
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
    let change = check_rule_change(
        AdapterStep::Run,
        call,
        call_text,
        runs_folder,
        &REQUEST_STEPS,
    )
    .map_err(fail_unchanged)?;
    let CheckedChange { action, lines, run } = &change;
    // This first read comes before the lock, so a refused change makes no
    // lock file.
    read_files_for_run(run, lines)?;
    let _lock = take_file_lock(&run.path().join(RULES_LOCK)).map_err(fail_unchanged)?;
    let (text, mut approved) = read_files_for_run(run, lines)?;
    // The writes run in this order, archive, then `rules.md`, then the hash
    // file. Each failure reports as unchanged only when no earlier write ran.
    // The old line of a changed rule goes to the archive as an ended rule
    // does. `hub rules import RUN` reads there that the user took a line out
    // of this run, and the record is written before the line leaves.
    let archives_removed_lines = matches!(action, ApprovalAction::End | ApprovalAction::Change);
    let archive_untouched = !archives_removed_lines;
    let rules_file_untouched = *action == ApprovalAction::Adopt;
    if archives_removed_lines {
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
        "{APPROVED_START}added {}, removed {} and adopted {} lines in rules.md",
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
    if check_lines_fit_rules(lines, &text, &REQUEST_STEPS).is_err() {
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
