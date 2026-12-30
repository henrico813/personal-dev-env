//! Asks the user before a rule changes. It does the work of
//! `hub rules add`, `change` and `end`. An ask is one question to the
//! user about one change. Read `run_rule_change` first, then
//! `find_or_store_ask` and `send_ask_to_program`. `hub rules import` with
//! no run folder asks the same way, once, about every rule that has no
//! approval.
//!
//! pdev's `request` program puts the question to the user. It starts
//! `hub approval prepare` to check a change and build its card, and
//! `hub approval run` to write the change after the user's yes. The
//! `approval_adapter` module runs both.

use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use jiff::civil::Date;
use jiff::{Timestamp, Zoned};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::approval_adapter::{
    APPROVED_START, ASK_AGAIN, ApprovalAction, RuleLines, check_files_are_plain, check_line_forms,
    check_lines_fit_rules, check_lists_fit_action, count_line_copies, open_hub_folder,
    replace_refused_characters,
};
use super::import::find_unapproved_rules;
use super::{RULE_START, RULES_LOCK, WAITING_FILE, read_approved_hashes, read_sorted_rules};
use crate::external::requests::REQUEST_EXPIRY;
use crate::sessions::facts;
use crate::shared::Outcome;
use crate::shared::run_folder::{RunFolder, take_file_lock, write_file_whole};
use crate::shared::{HubError, Tools};

/// The tool name pdev finds the adapter `hub approval` by.
const RULES_TOOL: &str = "hub-rules";
/// Goes before the tool's name, and asks again after a run that failed and
/// changed nothing.
const RETRY_OPTION: &str = "--retry";
/// The path `request` reads its own standard input by, in place of a file.
const STANDARD_INPUT: &str = "/dev/stdin";

/// Takes the place of `ASK_AGAIN` after a write that failed. A plain rerun
/// reads the saved failure again, so only `--retry` asks again.
const ASK_AGAIN_WITH_RETRY: &str = "Then run this command with --retry, which asks the user again.";

/// A request's ID as pdev prints it, the 64 hex digits of a SHA-256.
static REQUEST_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[0-9a-f]{64}\b").unwrap());

/// One command that asks the user to change a rule. A `number` is the
/// rule's number in the list that `hub rules` prints.
pub enum RuleChange {
    Add {
        rule: String,
    },
    /// Takes rule `number` out and appends `rule`.
    Change {
        number: usize,
        rule: String,
    },
    End {
        number: usize,
    },
    /// Changes no line. It asks the user to approve each rule of `rules.md`
    /// that has no approval, such as one written by hand.
    Import,
}

impl RuleChange {
    /// Returns the command's words after `hub rules`, such as `end 2`. A
    /// rerun finds its earlier ask by them.
    fn to_command_words(&self) -> String {
        match self {
            RuleChange::Add { rule } => format!("add {rule}"),
            RuleChange::Change { number, rule } => format!("change {number} {rule}"),
            RuleChange::End { number } => format!("end {number}"),
            RuleChange::Import => "import".to_owned(),
        }
    }

    /// Returns the number the command names a rule by, if it names one.
    fn find_rule_number(&self) -> Option<usize> {
        match self {
            RuleChange::Add { .. } | RuleChange::Import => None,
            RuleChange::Change { number, .. } | RuleChange::End { number } => Some(*number),
        }
    }

    /// Returns the action the approval program files the command under.
    fn to_approval_action(&self) -> ApprovalAction {
        match self {
            RuleChange::Add { .. } => ApprovalAction::Add,
            RuleChange::Change { .. } => ApprovalAction::Change,
            RuleChange::End { .. } => ApprovalAction::End,
            RuleChange::Import => ApprovalAction::Adopt,
        }
    }
}

/// The contents of `rules-waiting.json`, which only hub writes.
#[derive(Deserialize)]
struct WaitingFile {
    asks: Vec<WaitingAsk>,
}

/// One ask of a rules command whose last answer has not been read. A rerun
/// of the same words by the same agent hands `filed_text` over again, so it reads
/// the answer of this ask and looks no number up again.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct WaitingAsk {
    /// The agent name Herdr gives the session that asked, or `None` when
    /// hub could not find it.
    asker: Option<String>,
    /// The command's words, as `RuleChange::to_command_words` gives them.
    command_words: String,
    asked_at: Timestamp,
    /// The text handed to the approval program, which finds the request
    /// again by these bytes. It holds the lines and the token of the ask.
    filed_text: String,
}

/// What one run of a rules command hands to the approval program.
struct Ask {
    entry: WaitingAsk,
    /// Parsed from `entry.filed_text`, so the token is in it too.
    lines: RuleLines,
    /// What the agent reads before the answer, such as `rule 2 is: ...`.
    printed_before_answer: Vec<String>,
}

/// Why hub's own check refuses an ask now.
struct AskRefusal {
    /// What is wrong and the next step, in the words of a rules command.
    reason: String,
    /// The rule the ask takes out is no longer in `rules.md`, so the ask can
    /// never be written.
    is_rule_gone: bool,
}

/// What the approval program left when it ended.
struct ProgramResult {
    /// `None` when a signal stopped the program.
    code: Option<i32>,
    /// After a yes, holds the line that `hub approval run` printed.
    stdout: String,
    /// Worded for a caller that ran the program by hand.
    stderr: String,
}

/// Asks the user to add, change or end a rule, and prints the answer. The
/// rule changes only when the user says yes, and `hub approval` writes it.
/// A `change` or `end` first prints the rule its number names.
///
/// Each new ask is one question to the user. Until its answer is read, the
/// same command from the same agent reads that answer and looks its number
/// up no more, since the number may name another rule by then.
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
    retry: bool,
    program: &Path,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let run = &open_hub_folder(run.path(), tools.runs_folder).map_err(HubError::Usage)?;
    check_files_are_plain(run).map_err(HubError::Usage)?;
    let ask = find_or_store_ask(tools, run, change, retry, now)?;
    // These lines must come before the answer, which the approval program
    // may take 90 seconds to bring. A closed standard output must not stop
    // the command here, after the ask is stored.
    let mut stdout = io::stdout();
    for line in &ask.printed_before_answer {
        let _ = writeln!(stdout, "{line}");
    }
    let _ = stdout.flush();
    let action = change.to_approval_action();
    let result = send_ask_to_program(program, retry, run, action, &ask.entry.filed_text)?;
    let today = now.date();
    // Exit 0 counts as a yes only with the line `hub approval run` prints
    // after its write, so another program at the same path never reads as a
    // written change.
    let has_written_line = result.stdout.starts_with(APPROVED_START);
    let exit_with = |code, next_step: String| Err(HubError::Exited { code, next_step });
    // An ask is forgotten once its last answer is read. After that, the same
    // words are a new ask.
    let (answer, is_last_answer) = match result.code {
        Some(0) if has_written_line => {
            let mut lines: Vec<String> = result.stdout.lines().map(str::to_owned).collect();
            if change.find_rule_number().is_some() {
                lines.push(
                    "The numbers of other rules may have changed. Run hub rules to read them."
                        .to_owned(),
                );
            }
            (Ok(Outcome { lines }), true)
        }
        Some(0) => (
            exit_with(
                1,
                "the approval program ended without the result of the change, so nothing \
                 says that a rule changed. Run hub rules to read the rules as they are \
                 now, and ask the user to run pde-installer install."
                    .to_owned(),
            ),
            false,
        ),
        Some(2) => {
            let refusal = find_ask_refusal(tools, run, action, &ask.lines, today);
            let next_step = describe_program_refusal(refusal, &result.stderr);
            (exit_with(2, next_step), true)
        }
        Some(3) => {
            let request_id = find_request_id(&result.stderr);
            (exit_with(3, describe_wait(request_id.as_deref())), false)
        }
        Some(4) => (
            exit_with(
                4,
                "the user said no, so no rule changed. Run the command again only when \
                 the user asks for the change."
                    .to_owned(),
            ),
            true,
        ),
        Some(5) => {
            let refusal = find_ask_refusal(tools, run, action, &ask.lines, today);
            let is_rule_gone = refusal.as_ref().is_some_and(|found| found.is_rule_gone);
            let next_step = describe_failed_write(refusal, &result.stdout);
            (exit_with(5, next_step), is_rule_gone)
        }
        Some(6) => (
            exit_with(
                6,
                "the write was cut off, so rules.md and rules-archive.md may be half \
                 changed, and rules-approved.json may lack the approval of a rule. Ask \
                 the user to check both files by hand. Then run hub rules import with no \
                 RUN, which asks about each rule with no approval."
                    .to_owned(),
            ),
            true,
        ),
        // Any other code names no answer, so it comes out as a failed program.
        Some(code) => {
            let next_step = describe_program_failure(code, &result.stderr);
            (exit_with(1, next_step), false)
        }
        None => (
            exit_with(
                1,
                "the approval program was stopped before it answered, so hub cannot tell \
                 whether the user was asked. Run this same command again to read the \
                 answer."
                    .to_owned(),
            ),
            false,
        ),
    };
    let forgotten = if is_last_answer {
        forget_waiting_ask(run, &ask.entry)
    } else {
        Ok(())
    };
    // The answer matters more than a failed write of the waiting file, which
    // only makes a rerun read the same answer again.
    let outcome = answer?;
    forgotten.map(|()| outcome)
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
fn find_or_store_ask(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    retry: bool,
    now: &Zoned,
) -> Result<Ask, HubError> {
    // Herdr is asked before the lock is taken. A rule with a pull request or
    // card tag still makes `gh` or `card` run under the lock.
    let asker = find_asker_name(tools);
    let _lock = take_file_lock(&run.path().join(RULES_LOCK))?;
    let read = read_waiting_asks(run)?;
    let mut asks = read.clone();
    // pdev drops a request that got no answer this long after the ask.
    asks.retain(|ask| now.timestamp().duration_since(ask.asked_at) <= REQUEST_EXPIRY);
    let command_words = change.to_command_words();
    let earlier = asks
        .iter()
        .find(|ask| ask.asker == asker && ask.command_words == command_words)
        .cloned();
    let ask = match earlier {
        // Nothing is checked again here. After a yes the lines no longer
        // fit `rules.md`, and the approval program checks them itself
        // before it asks the user again for `--retry`.
        Some(entry) => {
            let lines: RuleLines =
                serde_json::from_str(&entry.filed_text).map_err(|_| make_damaged_file_error())?;
            Ask {
                printed_before_answer: describe_earlier_ask(tools, run, change, &lines, now.date()),
                entry,
                lines,
            }
        }
        None => {
            let ask = make_new_ask(tools, run, change, asker, command_words, retry, now)?;
            asks.push(ask.entry.clone());
            ask
        }
    };
    if asks != read {
        write_waiting_asks(run, &asks)?;
    }
    Ok(ask)
}

/// Builds and checks a new ask for the rule the command names today, with a
/// new token. `--retry` makes no new ask, since it only asks again.
fn make_new_ask(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    asker: Option<String>,
    command_words: String,
    retry: bool,
    now: &Zoned,
) -> Result<Ask, HubError> {
    if retry {
        return Err(HubError::Usage(
            "--retry found no earlier question of this command to ask again; it works \
             only after exit 5. Run hub rules to read the numbers, then run the command \
             without --retry."
                .to_owned(),
        ));
    }
    let mut lines = build_ask_lines(tools, run, change, now.date())?;
    lines.ask = Some(make_ask_token());
    let action = change.to_approval_action();
    check_before_asking(tools, run, action, &lines, now.date()).map_err(HubError::Usage)?;
    let named_rule = change.find_rule_number().zip(lines.remove.first());
    let printed_before_answer = named_rule
        .map(|(number, line)| format!("rule {number} is: {}", strip_rule_start(line)))
        .into_iter()
        .collect();
    let entry = WaitingAsk {
        asker,
        command_words,
        asked_at: now.timestamp(),
        filed_text: serde_json::to_string(&lines).expect("lists of text always serialize"),
    };
    Ok(Ask {
        entry,
        lines,
        printed_before_answer,
    })
}

/// Builds the lines a command asks about. A number is looked up in the live
/// rules as `hub rules` numbers them today.
fn build_ask_lines(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    today: Date,
) -> Result<RuleLines, HubError> {
    let mut lines = RuleLines::default();
    match change {
        RuleChange::Add { rule } => lines.add.push(format_rule_line(rule)?),
        RuleChange::Change { number, rule } => {
            let new_line = format_rule_line(rule)?;
            let old_line = find_live_rule(tools, run, *number, today)?;
            if old_line == new_line {
                return Err(HubError::Usage(format!(
                    "rule {number} already reads that, so there is nothing to change. \
                     Run hub rules to read the rules as they are."
                )));
            }
            lines.remove.push(old_line);
            lines.add.push(new_line);
        }
        RuleChange::End { number } => {
            lines
                .remove
                .push(find_live_rule(tools, run, *number, today)?);
        }
        RuleChange::Import => {
            lines.adopt = find_unapproved_rules(run)?;
            if lines.adopt.is_empty() {
                return Err(HubError::Usage(
                    "every rule in rules.md has the user's approval, so there is nothing \
                     to ask. Run hub rules to read the rules."
                        .to_owned(),
                ));
            }
        }
    }
    Ok(lines)
}

/// Returns the line of `rules.md` for a rule's text as the agent typed it.
/// It refuses text that is blank or starts with `- ` or a space.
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
/// Numbers count live rules only, the approved ones, in file order.
/// Unapproved rules print under `Unapproved` with no number, so they
/// take no number here.
fn find_live_rule(
    tools: &Tools<'_>,
    run: &RunFolder,
    number: usize,
    today: Date,
) -> Result<String, HubError> {
    let sorted = read_sorted_rules(run, tools, today)?;
    let mut live_rules = sorted.list_live_rules();
    let found = number
        .checked_sub(1)
        .and_then(|index| live_rules.nth(index));
    found.map(str::to_owned).ok_or_else(|| {
        HubError::Usage(format!(
            "no live rule {number}. hub rules lists {} live rules, numbered from 1. \
                 Run hub rules to read the numbers.",
            sorted.live_count
        ))
    })
}

/// Returns a new token for one ask, 16 random hex digits. `RuleLines::ask`
/// says what it is for.
fn make_ask_token() -> String {
    format!("{:016x}", RandomState::new().hash_one(0_u8))
}

/// Runs the checks of `hub approval prepare` on a change's lines before the
/// user is asked, so a refused change asks the user nothing. The caller has
/// checked the folder and its files.
fn check_before_asking(
    tools: &Tools<'_>,
    run: &RunFolder,
    action: ApprovalAction,
    lines: &RuleLines,
    today: Date,
) -> Result<(), String> {
    // A damaged file would fail the write after the yes, so it is refused here.
    read_approved_hashes(run).map_err(|error| error.to_string())?;
    let text = run
        .read_optional_file("rules.md")
        .map_err(|error| error.to_string())?;
    for line in &lines.add {
        check_rule_is_new(tools, run, &text, line, today)?;
    }
    check_lists_fit_action(action, lines)?;
    check_line_forms(lines)?;
    check_lines_fit_rules(lines, &text)
}

/// Refuses to add a line that `rules.md` holds, and says whether that rule
/// is live, unapproved or ended, since the next step differs. A live rule
/// is an approved one, as `hub rules` numbers them.
fn check_rule_is_new(
    tools: &Tools<'_>,
    run: &RunFolder,
    text: &str,
    line: &str,
    today: Date,
) -> Result<(), String> {
    if count_line_copies(text, line) == 0 {
        return Ok(());
    }
    let rule = replace_refused_characters(strip_rule_start(line));
    let sorted = read_sorted_rules(run, tools, today).map_err(|error| error.to_string())?;
    let live_number = sorted
        .list_live_rules()
        .zip(1..)
        .find_map(|(kept, number)| (kept == line).then_some(number));
    let is_unapproved = sorted.unapproved.iter().any(|held| held == line);
    Err(match live_number {
        Some(number) => format!(
            "rules.md already holds '{rule}' as live rule {number}, so there is nothing \
             to add. To reword it, run hub rules change {number} with the new text."
        ),
        // Adding it again would leave the unapproved copy in place.
        None if is_unapproved => format!(
            "rules.md already holds '{rule}' with no approval from the user, so hub \
             rules lists it under Unapproved. To have the user approve it, run hub rules \
             import."
        ),
        None => format!(
            "rules.md already holds '{rule}' as a rule that ended and is not pruned \
             yet, so hub rules does not list it. To make it live again, add it with \
             another end tag or with none."
        ),
    })
}

/// Runs hub's own checks on an ask again, after the approval program
/// refused it or its write failed. Returns what is wrong now, or `None` when
/// the checks pass. `rules.md` may have changed since the first check.
fn find_ask_refusal(
    tools: &Tools<'_>,
    run: &RunFolder,
    action: ApprovalAction,
    lines: &RuleLines,
    today: Date,
) -> Option<AskRefusal> {
    let text = run.read_optional_file("rules.md").unwrap_or_default();
    let mut held_lines = lines.remove.iter().chain(&lines.adopt);
    let gone_line = held_lines.find(|line| count_line_copies(&text, line) == 0);
    if let Some(line) = gone_line {
        return Some(AskRefusal {
            reason: format!(
                "the rule '{}' is no longer in rules.md, so nothing changed. Run hub \
                 rules to read the rules as they are now.",
                replace_refused_characters(strip_rule_start(line))
            ),
            is_rule_gone: true,
        });
    }
    let refused = check_before_asking(tools, run, action, lines, today).err()?;
    Some(AskRefusal {
        reason: refused,
        is_rule_gone: false,
    })
}

/// Says which rule an earlier ask was about, before its answer is read. When
/// the number names another rule by now, it says both, so the agent does not
/// take the answer for the rule that holds the number now.
fn describe_earlier_ask(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    lines: &RuleLines,
    today: Date,
) -> Vec<String> {
    let named_rule = change.find_rule_number().zip(lines.remove.first());
    let Some((number, asked_line)) = named_rule else {
        return Vec::new();
    };
    let asked_rule = strip_rule_start(asked_line);
    let line_now = find_live_rule(tools, run, number, today).ok();
    let first_line =
        format!("this is the answer to your earlier question about the rule: {asked_rule}");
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
/// its file, so no request file is left in the run folder, even when this
/// command is killed. `request` finds an earlier request by the action, these
/// bytes and the folder it runs in.
///
/// # Errors
/// Returns `HubError::Exited` with code 1 when the program cannot start.
fn send_ask_to_program(
    program: &Path,
    retry: bool,
    run: &RunFolder,
    action: ApprovalAction,
    filed: &str,
) -> Result<ProgramResult, HubError> {
    let mut command = Command::new(program);
    // `request` takes `--retry` only before the tool's name.
    if retry {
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
        stdout: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Returns the ID of the request that the approval program named on its
/// standard error, which is the SHA-256 that pdev names the request by.
fn find_request_id(stderr: &str) -> Option<String> {
    REQUEST_ID
        .find(stderr)
        .map(|found| found.as_str().to_owned())
}

/// Says what the agent does while the user has not answered. Hub cannot
/// tell whether a popup or a phone question reached the user, so it always
/// passes on the command the user answers with in a terminal.
fn describe_wait(request_id: Option<&str>) -> String {
    let wait = "the user has not answered yet. Nothing changes until the user says yes. \
                Run this same command again later to read the answer. If no popup or \
                phone question reached the user,";
    match request_id {
        Some(id) => format!(
            "{wait} tell them to answer in a terminal with pde-pr-approve {id}. Never \
             run that command yourself, since only the user answers."
        ),
        None => format!("{wait} tell them that a change to the hub's rules waits for an answer."),
    }
}

/// Says why a write after a yes failed and what the agent does now.
/// `refusal` is what hub's own check finds wrong now, and `stdout` the
/// reason that `hub approval run` saved, which is worded for another caller.
fn describe_failed_write(refusal: Option<AskRefusal>, stdout: &str) -> String {
    match refusal {
        Some(refusal) if refusal.is_rule_gone => {
            format!("the user said yes, but {}", refusal.reason)
        }
        Some(refusal) => format!(
            "the user said yes, but the write failed and changed no file, because {}",
            refusal.reason.replace(ASK_AGAIN, ASK_AGAIN_WITH_RETRY)
        ),
        None => format!(
            "the user said yes, but the write failed and changed no file. Run hub rules \
             to read the rules as they are now. To ask again, run this command with \
             --retry.{}",
            quote_for_user(stdout)
        ),
    }
}

/// Says what the agent does after the approval program's own check refused
/// a change that hub's check allowed a moment before.
fn describe_program_refusal(refusal: Option<AskRefusal>, stderr: &str) -> String {
    match refusal {
        Some(refusal) => refusal.reason,
        None => format!(
            "the approval program refused a change that this hub's own check allows, \
             so the user was not asked and no rule changed. The installed hub may \
             differ from this one. Ask the user to run pde-installer install. Then \
             run this same command again.{}",
            quote_for_user(stderr)
        ),
    }
}

/// Says what the agent does after the approval program failed with an exit
/// code that names no answer.
fn describe_program_failure(code: i32, stderr: &str) -> String {
    format!(
        "the approval program failed with exit {code}, and this run changed no rule. \
         Ask the user to run pde-installer install. Then run this same command again.{}",
        quote_for_user(stderr)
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

/// Reads the asks from `rules-waiting.json`. A missing file reads as no ask.
///
/// # Errors
/// Returns `HubError::Usage` for a file that is not what hub writes there,
/// since hub then cannot tell which rule an earlier command asked about.
fn read_waiting_asks(run: &RunFolder) -> Result<Vec<WaitingAsk>, HubError> {
    let Some(text) = run.read_file_if_exists(WAITING_FILE)? else {
        return Ok(Vec::new());
    };
    // Serde also reads a list as a struct's fields in order, so a text that
    // is no JSON object is refused first.
    let raw = serde_json::from_str::<Value>(&text).ok();
    let file = raw
        .filter(Value::is_object)
        .and_then(|raw| serde_json::from_value::<WaitingFile>(raw).ok());
    file.map(|file| file.asks)
        .ok_or_else(make_damaged_file_error)
}

/// Returns the refusal for a `rules-waiting.json` that hub cannot read.
fn make_damaged_file_error() -> HubError {
    HubError::Usage(format!(
        "{WAITING_FILE} in the run folder is damaged, so hub cannot tell which rule \
         an earlier command asked about. Nothing was asked. Delete that file, run \
         hub rules to read the numbers, then run this command again."
    ))
}

/// Replaces `rules-waiting.json` whole. The caller holds the rules lock.
fn write_waiting_asks(run: &RunFolder, asks: &[WaitingAsk]) -> Result<(), HubError> {
    let file = json!({"asks": asks});
    let mut text = serde_json::to_string_pretty(&file).expect("text and times always serialize");
    text.push('\n');
    write_file_whole(&run.path().join(WAITING_FILE), &text)
}

/// Forgets an ask whose last answer was read. It works under the rules
/// lock, so two commands never drop each other's ask.
fn forget_waiting_ask(run: &RunFolder, entry: &WaitingAsk) -> Result<(), HubError> {
    let _lock = take_file_lock(&run.path().join(RULES_LOCK))?;
    let mut asks = read_waiting_asks(run)?;
    // The token makes the filed text of each ask its own.
    asks.retain(|ask| ask.filed_text != entry.filed_text);
    write_waiting_asks(run, &asks)
}
