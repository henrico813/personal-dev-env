//! Does the work of `hub rules` and `hub rules prune`. `hub rules` prints
//! the rules of `rules.md` that still hold, and `hub rules prune` moves
//! ended rules to `rules-archive.md`. A rule is a `- ` line, and a tag at
//! its end, such as `(until: never)`, says when it ends. A rule with no
//! tag stays live. Only a rule the user approved is live. A rule with no
//! hash in `rules-approved.json` prints under `Unapproved`, after the
//! other lines, until `hub rules import` with no RUN asks about it.
//! Through the date in `rules-adopt-pending`, such rules stay live
//! instead.
//!
//! The `change` module runs `hub rules add`, `change` and `end`, which
//! ask the user before a rule changes. The `approval_adapter` module
//! runs `hub approval`, which checks such a change and writes it after
//! the user's yes. The `import` module runs `hub rules import`, the
//! reader of `rules-approved.json`.

mod approval_adapter;
mod change;
mod import;

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::LazyLock;

use jiff::civil::Date;
use regex::Regex;
use sha2::{Digest, Sha256};

use crate::external::cards::{CardKey, ListedCard, Stage};
use crate::shared::run_folder::{RunFolder, take_file_lock, write_file_whole};
use crate::shared::{HubError, Outcome, Tools};

pub(crate) use approval_adapter::{prepare_rule_change, write_approved_change};
pub(crate) use change::RULES_TOOL;
pub use change::{RuleChange, run_rule_change};
pub use import::copy_approved_rules;

/// The model in `rules.md`, written as `--model '<provider>/<model>#<effort>'`.
static RULES_MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"--model '([^']+)'").unwrap());

/// A regent hub's Pi model in `rules.md`, written as
/// `--regent-model '<provider>/<model>#<thinking level>'`.
static RULES_REGENT_MODEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"--regent-model '([^']+)'").unwrap());

/// Past this many live rules, `hub handoff` warns, since every new hub
/// reads them all.
pub(crate) const LIVE_RULE_LIMIT: usize = 40;

/// Prune and each approved change hold this lock from their read of
/// `rules.md` to their last write, so neither undoes the other.
const RULES_LOCK: &str = "rules.md.lock";
/// Holds the rules that ended and the old line of each changed rule.
const ARCHIVE_FILE: &str = "rules-archive.md";
/// Holds the SHA-256 of each line of `rules.md` that the user approved. A
/// line that a change, an end or a prune takes out of `rules.md` loses its hash.
const APPROVED_FILE: &str = "rules-approved.json";
/// Holds each `add`, `change`, `end` and `import` ask whose last answer has
/// not been read, so a rerun of the same command reads that answer.
const WAITING_FILE: &str = "rules-waiting.json";
/// The installer's marker in each hub folder that existed before rules
/// needed the user's yes. Through its date, rules with no hash stay live.
const ADOPT_MARKER_FILE: &str = "rules-adopt-pending";
/// The files a rules command or `hub approval` reads or writes. A link in
/// place of one would take a read or a write out of the run folder.
const RULES_FILES: [&str; 6] = [
    "rules.md",
    ARCHIVE_FILE,
    RULES_LOCK,
    WAITING_FILE,
    APPROVED_FILE,
    ADOPT_MARKER_FILE,
];

/// Starts each rule's line in `rules.md`. `hub rules` and its commands show
/// and take a rule's text without it.
const RULE_START: &str = "- ";

/// The end tag at the end of a rule, such as `(until: never)`.
static END_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(until: ([^()]+)\)\s*$").unwrap());
/// A pull request end, such as `pr owner/name#39 merged`.
static PR_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^pr ([\w.-]+/[\w.-]+)#([0-9]+) merged$").unwrap());
/// A card end, such as `card DEMO-KB-007 done`.
static CARD_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^card (\S+) done$").unwrap());

/// The `rules-adopt-pending` file. Through its date, rules without a
/// hash in `rules-approved.json` stay live, so an old folder keeps its
/// rules until the user approves them.
#[derive(serde::Deserialize)]
struct AdoptMarker {
    until: Date,
}

/// The lines of `rules.md` once each rule's end is checked.
#[derive(Default)]
pub(crate) struct SortedRules {
    /// Every line but the ended rules, in file order.
    pub(crate) kept: Vec<String>,
    pub(crate) ended: Vec<String>,
    /// How many kept lines are live rules, which are the approved ones.
    /// Through the date in `rules-adopt-pending`, rules with no hash
    /// count as live too, and `unapproved` is empty.
    pub(crate) live_count: usize,
    /// Kept rule lines the user has not approved, printed under
    /// `Unapproved` and not live. Empty through the marker's date.
    pub(crate) unapproved: Vec<String>,
    /// One line per rule whose end could not be checked. Each such
    /// rule stays live, so a failed check never hides a rule.
    pub(crate) warnings: Vec<String>,
}

impl SortedRules {
    /// Returns the kept rules that are live, in file order. A live
    /// rule is a `- ` line that is not in `unapproved`.
    pub(crate) fn list_live_rules(&self) -> impl Iterator<Item = &str> {
        self.kept
            .iter()
            .filter(|line| line.starts_with(RULE_START) && !self.unapproved.contains(line))
            .map(String::as_str)
    }
}

/// Prints the kept lines of `rules.md` except the unapproved rules.
/// Then it prints `Unapproved` with those rules, a count line, then a
/// warning per rule it could not check. Each live rule gets its number,
/// counted from 1 in file order, in place of its `- `. With `prune`, it
/// moves the ended rules to `rules-archive.md` and prints how many it
/// moved, then the warnings.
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
        // The hashes are read first, so a damaged file stops prune before
        // it moves a rule.
        let approved = read_approved_hashes(run)?;
        move_ended_rules(run, &sorted)?;
        let ended: BTreeSet<String> = sorted.ended.iter().map(|line| hash_line(line)).collect();
        if !approved.is_disjoint(&ended) {
            write_approved_hashes(run, &(&approved - &ended))?;
        }
        lines.push(format!(
            "moved {} ended rules to rules-archive.md; {} live rules left",
            sorted.ended.len(),
            sorted.live_count
        ));
    } else {
        let mut number = 0;
        for line in &sorted.kept {
            if sorted.unapproved.contains(line) {
                continue;
            }
            match line.strip_prefix(RULE_START) {
                Some(text) => {
                    number += 1;
                    lines.push(format!("{number}. {text}"));
                }
                None => lines.push(line.clone()),
            }
        }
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

/// Splits `rules.md` text into kept lines and ended rules.
pub(crate) fn sort_rules(text: &str, tools: &Tools<'_>, today: Date) -> SortedRules {
    let mut sorted = SortedRules::default();
    // `card list` runs at most once, on the first rule that names a card.
    let mut card_list = None;
    for line in text.lines() {
        let is_rule = line.starts_with(RULE_START);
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

/// Splits `rules.md` into kept lines and ended rules, then lists each kept
/// rule the user has not approved in `unapproved`. Through the date in
/// `rules-adopt-pending`, such rules stay live instead, and `unapproved`
/// stays empty. `live_count` counts only live rules.
///
/// # Errors
/// `HubError::File` when `rules.md` or `rules-adopt-pending` cannot be
/// read, and `HubError::Usage` when `rules-approved.json` or
/// `rules-adopt-pending` is damaged.
pub(crate) fn read_sorted_rules(
    run: &RunFolder,
    tools: &Tools<'_>,
    today: Date,
) -> Result<SortedRules, HubError> {
    let mut sorted = sort_rules(&run.read_optional_file("rules.md")?, tools, today);
    let approved = read_approved_hashes(run)?;
    let unapproved: Vec<String> = sorted
        .kept
        .iter()
        .filter(|line| line.starts_with(RULE_START) && !approved.contains(&hash_line(line)))
        .cloned()
        .collect();
    if unapproved.is_empty() {
        return Ok(sorted);
    }
    match read_adopt_marker(run)? {
        Some(marker) if today <= marker.until => {
            let count = unapproved.len();
            let (noun, verb) = if count == 1 {
                ("rule", "stays")
            } else {
                ("rules", "stay")
            };
            sorted.warnings.push(format!(
                "{count} unapproved {noun} {verb} live through {}; run hub rules import",
                marker.until
            ));
            return Ok(sorted);
        }
        Some(marker) => sorted.warnings.push(format!(
            "unapproved rules stopped counting after {}; run hub rules import",
            marker.until
        )),
        None => {}
    }
    sorted.live_count = sorted.live_count.saturating_sub(unapproved.len());
    sorted.unapproved = unapproved;
    Ok(sorted)
}

/// Reads `rules-adopt-pending`, where a missing file means no marker.
///
/// # Errors
/// `HubError::File` when the file cannot be read. `HubError::Usage` with
/// the next step when it is not the marker the installer writes.
fn read_adopt_marker(run: &RunFolder) -> Result<Option<AdoptMarker>, HubError> {
    let Some(text) = run.read_file_if_exists(ADOPT_MARKER_FILE)? else {
        return Ok(None);
    };
    serde_json::from_str(&text).map(Some).map_err(|_| {
        HubError::Usage(format!(
            "{ADOPT_MARKER_FILE} in {} is damaged, so hub cannot tell whether the rules \
             the user has not approved stay live. Nothing changed. Ask the user to delete \
             that file. Then run hub rules import, which asks the user to approve those \
             rules.",
            run.path().display()
        ))
    })
}

/// Removes `rules-adopt-pending`, where a missing file is no error.
fn remove_adopt_marker(run: &RunFolder) -> io::Result<()> {
    match fs::remove_file(run.path().join(ADOPT_MARKER_FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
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

/// Reads `rules-approved.json`, where a missing file reads as no approved line.
///
/// # Errors
/// Returns `HubError::Usage` with the next step for a file that is not the
/// list hub writes there.
fn read_approved_hashes(run: &RunFolder) -> Result<BTreeSet<String>, HubError> {
    let Some(text) = run.read_file_if_exists(APPROVED_FILE)? else {
        return Ok(BTreeSet::new());
    };
    serde_json::from_str(&text).map_err(|_| {
        HubError::Usage(format!(
            "{APPROVED_FILE} in {} is damaged, so hub cannot tell which rules the user \
             approved there. Nothing changed. Ask the user to delete that file, which \
             leaves every rule of that folder with no approval. Then run this command \
             again.",
            run.path().display()
        ))
    })
}

/// Replaces `rules-approved.json` whole. The caller holds the rules lock.
fn write_approved_hashes(run: &RunFolder, approved: &BTreeSet<String>) -> Result<(), HubError> {
    let mut text =
        serde_json::to_string_pretty(approved).expect("a list of text always serializes");
    text.push('\n');
    write_file_whole(&run.path().join(APPROVED_FILE), &text)
}

/// Returns the SHA-256 of the line's bytes in lowercase hex.
fn hash_line(line: &str) -> String {
    let digest = Sha256::digest(line.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Returns the model of the last `--model '...'` in a live rule of
/// `rules.md`, or an error when no live rule names one. A line the
/// user never approved counts only through the date in the
/// `rules-adopt-pending` file.
///
/// # Errors
///
/// `HubError::NotDone` naming the file's full path when no live
/// rule names the model, and saying to run `hub rules import` when
/// an unapproved rule does. `HubError::File` when `rules.md`,
/// `rules-approved.json` or `rules-adopt-pending` cannot be read.
pub(crate) fn read_rules_model(
    run: &RunFolder,
    tools: &Tools<'_>,
    today: Date,
) -> Result<String, HubError> {
    find_model_in_live_rules(run, &RULES_MODEL, tools, today, "--model")
}

/// Returns the model of the last `--regent-model '...'` in a live
/// rule of `rules.md`, with the errors of `read_rules_model`.
pub(crate) fn read_rules_regent_model(
    run: &RunFolder,
    tools: &Tools<'_>,
    today: Date,
) -> Result<String, HubError> {
    find_model_in_live_rules(run, &RULES_REGENT_MODEL, tools, today, "--regent-model")
}

/// Returns the model in the last live rule that names one, or an
/// error naming the file's full path and `flag`. The model is the
/// text the pattern's first group captures.
fn find_model_in_live_rules(
    run: &RunFolder,
    pattern: &Regex,
    tools: &Tools<'_>,
    today: Date,
    flag: &str,
) -> Result<String, HubError> {
    let sorted = read_sorted_rules(run, tools, today)?;
    if let Some(last) = sorted
        .list_live_rules()
        .flat_map(|line| pattern.captures_iter(line))
        .last()
    {
        return Ok(last[1].to_owned());
    }
    let rules = run.path().join("rules.md");
    if sorted.unapproved.iter().any(|line| pattern.is_match(line)) {
        return Err(HubError::NotDone(format!(
            "{} has a {flag} '...' line the user has not approved; run hub rules import",
            rules.display()
        )));
    }
    Err(HubError::NotDone(format!(
        "{} has no live {flag} '...' rule",
        rules.display()
    )))
}
