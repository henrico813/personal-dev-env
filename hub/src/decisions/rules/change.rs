//! Asks the user before a rule changes. It does the work of
//! `hub rules add`, `change` and `end`. An ask is one question to the
//! user about one change. Read `run_rule_change` first, then
//! `find_or_store_rule_ask`. The `approval_asks` module keeps each ask until its
//! last answer is read. `hub rules import` with no run folder asks the
//! same way, once, about every rule that has no approval.
//!
//! pdev's `request` program puts the question to the user. It starts
//! `hub approval prepare` to check a change and build its card, and
//! `hub approval run` to write the change after the user's yes. The
//! `approval_adapter` module runs both.

use std::io::{self, Write};
use std::path::Path;

use jiff::Zoned;
use jiff::civil::Date;

use super::approval_adapter::{
    APPROVED_START, ASK_AGAIN, ApprovalAction, RuleLines, check_files_are_plain, check_line_forms,
    check_lines_fit_rules, check_lists_fit_action, count_line_copies, open_hub_folder,
    replace_refused_characters,
};
use super::import::find_unapproved_rules;
use super::{RULE_START, RULES_LOCK, WAITING_FILE, read_approved_hashes, read_sorted_rules};
use crate::decisions::adapters::{describe_wait, join_program_lines};
use crate::decisions::approval_asks::{
    self, AskFiles, StoredAsk, WaitingAsk, forget_waiting_ask, make_ask_token,
    make_damaged_file_error, send_ask_to_program,
};
use crate::shared::Outcome;
use crate::shared::run_folder::RunFolder;
use crate::shared::{HubError, Tools};

/// The tool name pdev finds the adapter `hub approval` by.
pub(crate) const RULES_TOOL: &str = "hub-rules";

/// Takes the place of `ASK_AGAIN` after a write that failed. A plain rerun
/// reads the saved failure again, so only `--retry` asks again.
const ASK_AGAIN_WITH_RETRY: &str = "Then run this command with --retry, which asks the user again.";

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
    let files = make_ask_files(run);
    let ask = find_or_store_rule_ask(tools, &files, run, change, retry, now)?;
    // These lines must come before the answer, which the approval program
    // may take 90 seconds to bring. A closed standard output must not stop
    // the command here, after the ask is stored.
    let mut stdout = io::stdout();
    for line in &ask.printed_before_answer {
        let _ = writeln!(stdout, "{line}");
    }
    let _ = stdout.flush();
    let action = change.to_approval_action();
    let tool_and_action = [RULES_TOOL, action.as_str()];
    let result = send_ask_to_program(
        program,
        retry,
        run.path(),
        tool_and_action,
        &ask.entry.filed_text,
    )?;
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
            let next_step = describe_wait(&result.stderr, "a change to the hub's rules");
            (exit_with(3, next_step), false)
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
        forget_waiting_ask(&files, &ask.entry)
    } else {
        Ok(())
    };
    // The answer matters more than a failed write of the waiting file, which
    // only makes a rerun read the same answer again.
    let outcome = answer?;
    forgotten.map(|()| outcome)
}

/// Returns where the rules commands of `run` keep their waiting asks. The
/// rules lock guards `rules-waiting.json` too.
fn make_ask_files(run: &RunFolder) -> AskFiles<'_> {
    AskFiles {
        folder: run.path(),
        waiting: WAITING_FILE,
        lock: RULES_LOCK,
        folder_name: "the run folder",
        list_command: "hub rules",
    }
}

/// Returns the ask this run hands over. That is the waiting ask of the same
/// words and agent, or a new one, which `approval_asks::find_or_store_ask`
/// stores before the user is asked. A rule with a pull request or card tag
/// makes `gh` or `card` run under the rules lock.
fn find_or_store_rule_ask(
    tools: &Tools<'_>,
    files: &AskFiles<'_>,
    run: &RunFolder,
    change: &RuleChange,
    retry: bool,
    now: &Zoned,
) -> Result<Ask, HubError> {
    let make_new = || make_new_ask(tools, run, change, retry, now);
    let stored =
        approval_asks::find_or_store_ask(tools, files, change.to_command_words(), now, make_new)?;
    match stored {
        // Nothing is checked again here. After a yes the lines no longer
        // fit `rules.md`, and the approval program checks them itself
        // before it asks the user again for `--retry`.
        StoredAsk::Earlier(entry) => {
            let lines: RuleLines = serde_json::from_str(&entry.filed_text)
                .map_err(|_| make_damaged_file_error(files))?;
            Ok(Ask {
                printed_before_answer: describe_earlier_ask(tools, run, change, &lines, now.date()),
                entry,
                lines,
            })
        }
        StoredAsk::New(entry, (lines, printed_before_answer)) => Ok(Ask {
            entry,
            lines,
            printed_before_answer,
        }),
    }
}

/// Builds and checks a new ask for the rule the command names today, with a
/// new token. Returns the text to file, with its lines and what to print
/// before the answer. `--retry` makes no new ask, since it only asks again.
fn make_new_ask(
    tools: &Tools<'_>,
    run: &RunFolder,
    change: &RuleChange,
    retry: bool,
    now: &Zoned,
) -> Result<(String, (RuleLines, Vec<String>)), HubError> {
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
    let filed_text = serde_json::to_string(&lines).expect("lists of text always serialize");
    Ok((filed_text, (lines, printed_before_answer)))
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
    let reason = replace_refused_characters(&join_program_lines(reason));
    let has_no_reason = reason.is_empty();
    let names_program = reason.to_lowercase().contains("request");
    let names_tool = reason.contains(RULES_TOOL);
    if has_no_reason || names_program || names_tool {
        return String::new();
    }
    format!(" If it fails again, give the user this reason: '{reason}'.")
}
