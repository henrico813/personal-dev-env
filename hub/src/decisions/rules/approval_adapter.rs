//! Does the work of `hub approval`. It is the adapter that pdev's
//! `request` program starts for a change to `rules.md`. `prepare` checks
//! the change and builds the card the user reads, and `run` writes the
//! change after the user's yes. Read `run_approval_adapter` first. Each
//! refusal is a `String`, the text that `request` prints.

use std::collections::BTreeSet;
use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    ARCHIVE_FILE, RULE_START, RULES_FILES, RULES_LOCK, append_to_archive, hash_line,
    read_approved_hashes, remove_adopt_marker, write_approved_hashes,
};
use crate::shared::HubError;
use crate::shared::Outcome;
use crate::shared::run_folder::{RunFolder, take_file_lock, write_file_whole};
use crate::shared::run_folder_search::{RUN_PREFIX, is_run_folder_in};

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

/// Starts the line that `hub approval run` prints after its write. A rules
/// command takes only an exit 0 with this line for a written change.
pub(super) const APPROVED_START: &str = "approved; ";
/// Ends the refusal of a folder that is no hub's run folder.
pub(super) const USE_RUN_FOLDER: &str =
    "Use the hub's run folder, which hub rules takes with --run.";
/// Ends a refusal once the user or the agent fixed what it names.
pub(super) const ASK_AGAIN: &str = "Then run this command again.";

/// Ends the refusal of a `remove` line that is no rule, such as a heading.
const LIST_ONLY_RULES: &str =
    "List only rules in the request. Ask the user to edit any other line of rules.md by hand.";

/// The action hub files a change under with pdev's approval program, such
/// as `add-rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ApprovalAction {
    Add,
    Change,
    /// Moves the lines to `rules-archive.md`, as prune does.
    End,
    /// Records the user's approval of lines that `rules.md` holds, and writes
    /// no line. Only `hub rules import` files it.
    Adopt,
}

impl ApprovalAction {
    /// Returns the action as pdev's approval program takes it, such as
    /// `end-rules`.
    pub(super) fn as_str(self) -> &'static str {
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
        match name {
            "add-rules" => Ok(ApprovalAction::Add),
            "change-rules" => Ok(ApprovalAction::Change),
            "end-rules" => Ok(ApprovalAction::End),
            "adopt-rules" => Ok(ApprovalAction::Adopt),
            _ => Err(format!(
                "unknown action {}. Use one of add-rules, change-rules, end-rules, \
                 adopt-rules.",
                replace_refused_characters(name)
            )),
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
pub(super) struct RuleLines {
    pub(super) add: Vec<String>,
    /// Lines to take out of `rules.md`, which must hold each one once.
    pub(super) remove: Vec<String>,
    /// Lines to approve as `rules.md` holds them, each one once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) adopt: Vec<String>,
    /// A token that `hub rules add`, `change`, `end` and `import` make for each
    /// new ask. `request` finds a saved request by the file's bytes, so the token
    /// keeps a new ask from reading the result of an earlier one for the same
    /// lines. Prepare takes it out, so the card and the payload hold none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) ask: Option<String>,
}

/// What prepare saves for run, which is all that run writes.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovedPayload {
    /// The path the card named, with every link in it resolved.
    folder: String,
    lines: RuleLines,
}

/// One call from `request`, as JSON on standard input.
#[derive(Deserialize)]
struct AdapterCall {
    protocol: u32,
    action: String,
    /// The folder `request` ran in, which must be a hub's run folder.
    directory: PathBuf,
    /// The JSON of the request file, sent to prepare.
    /// Hub reads the lines from the call's text, as `PrepareInput` says.
    #[serde(default)]
    input: Value,
    /// What prepare returned for the request, sent to run.
    #[serde(default)]
    payload: Value,
}

/// The request file inside a prepare call, read from the call's text. There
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

/// Answers one JSON call from `request` with one JSON line, where a refusal
/// or a failed run is an `Ok` reply. `runs_folder` is the folder hubs make
/// their run folders in, and a change to a folder that is not right inside it
/// is refused.
///
/// # Errors
/// Returns an error only when the call does not parse or its protocol is not
/// 1. After such an error `request` cannot tell whether run wrote.
pub fn run_approval_adapter(
    step: AdapterStep,
    call_text: &str,
    runs_folder: &Path,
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
        AdapterStep::Run => match write_approved_change(&call, call_text, runs_folder) {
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

/// Checks a change and returns the payload and the approval card, which
/// both come from the lines read here. It only reads files, and each `Err`
/// holds the refusal text that `request` prints.
fn prepare_rule_change(
    call: &AdapterCall,
    call_text: &str,
    runs_folder: &Path,
) -> Result<Value, String> {
    let change = check_rule_change(AdapterStep::Prepare, call, call_text, runs_folder)?;
    // A damaged file would fail the write after the yes. This refusal also
    // stops `--retry`, which skips hub's own check before asking.
    read_approved_hashes(&change.run).map_err(|error| error.to_string())?;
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
/// wrong, and ends with the next step.
fn check_rule_change(
    step: AdapterStep,
    call: &AdapterCall,
    call_text: &str,
    runs_folder: &Path,
) -> Result<CheckedChange, String> {
    let action: ApprovalAction = call.action.parse()?;
    let (lines, saved_folder) = read_call_lines(step, call, call_text)?;
    check_lists_fit_action(action, &lines)?;
    check_line_forms(&lines)?;
    let run = open_hub_folder(&call.directory, runs_folder)?;
    let folder_now = run.path().to_string_lossy();
    if let Some(saved_folder) = saved_folder.filter(|saved| *saved != folder_now) {
        return Err(format!(
            "the folder is now {folder_now}, and the card named {}. \
             File the request again.",
            replace_refused_characters(&saved_folder)
        ));
    }
    check_files_are_plain(&run)?;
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
                return Err("the request file does not hold one JSON object. Write the \
                            file as one JSON object with the lists add and remove."
                    .to_owned());
            }
            let PrepareInput { mut input } =
                serde_json::from_str(call_text).map_err(|error| describe_input_error(&error))?;
            // The token only makes the file's bytes differ, so it goes no further.
            input.ask = None;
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
/// adapter call and not in the request file.
fn describe_input_error(error: &serde_json::Error) -> String {
    let reason = error.to_string();
    match reason.rfind(" at line ") {
        Some(end) => reason[..end].to_owned(),
        None => reason,
    }
}

/// Refuses lines whose kinds do not match the action.
pub(super) fn check_lists_fit_action(
    action: ApprovalAction,
    lines: &RuleLines,
) -> Result<(), String> {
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
pub(super) fn check_line_forms(lines: &RuleLines) -> Result<(), String> {
    let ask_user_to_correct = format!("{ASK_USER_TO_CORRECT} {ASK_AGAIN}");
    let proposed = lines.add.iter().map(|line| (line, false));
    let held = lines.remove.iter().chain(&lines.adopt);
    let held = held.map(|line| (line, true));
    let mut seen = BTreeSet::new();
    for (line, is_held) in proposed.chain(held) {
        // A held line is one that `rules.md` holds. The agent cannot write it
        // another way, so `held_fix` sends the agent to the user.
        let pick_fix = |own_fix, held_fix| if is_held { held_fix } else { own_fix };
        if let Some(refused) = line.chars().find(|character| !is_plain_ascii(*character)) {
            return Err(format!(
                "'{}' holds U+{:04X}. {ONLY_PLAIN_ASCII} {}",
                replace_refused_characters(line),
                u32::from(refused),
                pick_fix(
                    "Write the line with plain ASCII characters only.",
                    &ask_user_to_correct
                )
            ));
        }
        if line.ends_with(' ') {
            return Err(format!(
                "'{line}' ends in a space, which a card cannot show. {}",
                pick_fix("Write the line without it.", &ask_user_to_correct)
            ));
        }
        if !line.starts_with(RULE_START) {
            return Err(format!(
                "'{line}' does not start with '- ', so it is not a rule. {}",
                pick_fix("Start the line with '- '.", LIST_ONLY_RULES)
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
pub(super) fn replace_refused_characters(text: &str) -> String {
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
pub(super) fn open_hub_folder(directory: &Path, runs_folder: &Path) -> Result<RunFolder, String> {
    let Ok(resolved) = fs::canonicalize(directory) else {
        return Err(format!(
            "no folder at {}. {USE_RUN_FOLDER}",
            replace_refused_characters(&directory.to_string_lossy())
        ));
    };
    let Some(path_text) = resolved.to_str() else {
        return Err("the folder's path is not UTF-8 text. Rename the folder.".to_owned());
    };
    // A link in the path of `runs_folder` is resolved too, as the folder's is.
    let runs_folder = fs::canonicalize(runs_folder).unwrap_or_else(|_| runs_folder.to_owned());
    // The resolved path is tested, so a `herdr-hub.*` link to a folder
    // elsewhere is refused.
    if !is_run_folder_in(&resolved, &runs_folder) {
        return Err(format!(
            "{} is no hub run folder. Hubs make their run folders as \
             {}/{RUN_PREFIX}*. {USE_RUN_FOLDER}",
            replace_refused_characters(path_text),
            replace_refused_characters(&runs_folder.to_string_lossy())
        ));
    }
    // The path above the name is the runs folder's, which no request picks.
    // It may hold any character, such as a character outside ASCII.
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
            "the run folder's name is {} characters long, and a card shows at most {}. \
             Give the run folder a shorter name.",
            row_length - WHERE_ROW_END.len(),
            CARD_WIDTH - WHERE_ROW_END.len()
        ));
    }
    RunFolder::open(&resolved).map_err(|error| error.to_string())
}

/// Refuses a run folder where one of `RULES_FILES` is a link, which would
/// take a read or a write out of the run folder.
pub(super) fn check_files_are_plain(run: &RunFolder) -> Result<(), String> {
    for name in RULES_FILES {
        let is_link = fs::symlink_metadata(run.path().join(name))
            .is_ok_and(|metadata| metadata.file_type().is_symlink());
        if is_link {
            return Err(format!(
                "{name} in {} is a link. Hub writes only plain files in a run folder. \
                 Replace the link with the file itself. {ASK_AGAIN}",
                run.path().display()
            ));
        }
    }
    Ok(())
}

/// Refuses lines that the text of `rules.md` cannot take as the card shows
/// them. A remove or adopt line must be there once and an add line not at all.
pub(super) fn check_lines_fit_rules(lines: &RuleLines, text: &str) -> Result<(), String> {
    let count_copies = |line: &String| count_line_copies(text, line);
    for line in lines.remove.iter().chain(&lines.adopt) {
        match count_copies(line) {
            0 => {
                return Err(format!(
                    "'{line}' is not in rules.md. List only lines that rules.md holds. \
                     {ASK_AGAIN}"
                ));
            }
            1 => {}
            count => {
                return Err(format!(
                    "rules.md holds '{line}' {count} times. Ask the user to remove the \
                     extra copies by hand. {ASK_AGAIN}"
                ));
            }
        }
    }
    if let Some(line) = lines.add.iter().find(|line| count_copies(line) > 0) {
        return Err(format!(
            "'{line}' is already in rules.md. Leave the line out. {ASK_AGAIN}"
        ));
    }
    Ok(())
}

pub(super) fn count_line_copies(text: &str, line: &str) -> usize {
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
) -> Result<String, RunFailure> {
    let change = check_rule_change(AdapterStep::Run, call, call_text, runs_folder)
        .map_err(fail_unchanged)?;
    let CheckedChange { action, lines, run } = &change;
    let _lock = take_file_lock(&run.path().join(RULES_LOCK)).map_err(fail_unchanged)?;
    let text = run.read_optional_file("rules.md").map_err(fail_unchanged)?;
    if check_lines_fit_rules(lines, &text).is_err() {
        return Err(fail_unchanged(
            "rules.md changed after the user was asked; ask again",
        ));
    }
    let mut approved = read_approved_hashes(run).map_err(fail_unchanged)?;
    // The archive gets each line taken out before `rules.md` loses it. There
    // `hub rules import` reads that the user ended or changed a rule here.
    let archives_old_lines = matches!(action, ApprovalAction::End | ApprovalAction::Change);
    if archives_old_lines {
        append_to_archive(run, &lines.remove).map_err(|error| RunFailure {
            reason: error.to_string(),
            unchanged: false,
        })?;
    }
    let keeps_rules_file = *action == ApprovalAction::Adopt;
    if !keeps_rules_file {
        let kept = text
            .lines()
            .filter(|line| !lines.remove.iter().any(|old| old == line));
        let new_text: String = kept
            .chain(lines.add.iter().map(String::as_str))
            .map(|line| format!("{line}\n"))
            .collect();
        write_file_whole(&run.path().join("rules.md"), &new_text).map_err(|error| RunFailure {
            reason: error.to_string(),
            unchanged: !archives_old_lines,
        })?;
    }
    for line in &lines.remove {
        approved.remove(&hash_line(line));
    }
    approved.extend(
        lines
            .add
            .iter()
            .chain(&lines.adopt)
            .map(|line| hash_line(line)),
    );
    // The hashes come last. A failure here leaves an added rule with no
    // approval, which `hub rules import` then asks about.
    write_approved_hashes(run, &approved).map_err(|error| RunFailure {
        reason: error.to_string(),
        unchanged: keeps_rules_file,
    })?;
    // The hashes now keep the adopted lines live, so the marker can go.
    // A marker left behind would keep later hand-written lines live too.
    if *action == ApprovalAction::Adopt {
        remove_adopt_marker(run).map_err(|error| RunFailure {
            reason: format!("could not remove rules-adopt-pending, {error}"),
            unchanged: false,
        })?;
    }
    Ok(describe_written_change(*action, lines))
}

/// Returns the line run prints after its write, such as
/// `approved; added 1 line to rules.md`.
fn describe_written_change(action: ApprovalAction, lines: &RuleLines) -> String {
    let count_lines = |lines: &[String]| match lines.len() {
        1 => "1 line".to_owned(),
        count => format!("{count} lines"),
    };
    let written = match action {
        ApprovalAction::Add => format!("added {} to rules.md", count_lines(&lines.add)),
        ApprovalAction::Change => format!("replaced {} in rules.md", count_lines(&lines.remove)),
        ApprovalAction::End => format!("moved {} to {ARCHIVE_FILE}", count_lines(&lines.remove)),
        ApprovalAction::Adopt => format!(
            "recorded the approval of {} of rules.md",
            count_lines(&lines.adopt)
        ),
    };
    format!("{APPROVED_START}{written}")
}

fn fail_unchanged(reason: impl Display) -> RunFailure {
    RunFailure {
        reason: reason.to_string(),
        unchanged: true,
    }
}
