//! Runs `hub rules`, which prints the rules of `rules.md` that still
//! hold, and `hub rules prune`, which moves ended rules to
//! `rules-archive.md`. A rule is a `- ` line, and a tag at its end,
//! such as `(until: never)`, says when it ends. A rule with no tag stays live.
//!
//! The `change` module runs `hub rules add`, `change` and `end`, which ask
//! the user before a rule changes. The `adapter` module runs `hub approval`,
//! which checks such a change and writes it after the user's yes. The `import`
//! module runs `hub rules import`, the reader of `rules-approved.json`.

mod adapter;
mod change;
mod import;

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::LazyLock;

use jiff::civil::Date;
use regex::Regex;
use sha2::{Digest, Sha256};

use super::Outcome;
use crate::external::cards::{CardKey, ListedCard, Stage};
use crate::shared::run_folder::{RunFolder, take_file_lock, write_file_whole};
use crate::shared::{HubError, Tools};

pub use adapter::{AdapterStep, run_approval_adapter};
pub use change::{RuleChange, run_rule_change};
pub use import::copy_approved_rules;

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
/// The files a rules command or `hub approval` reads or writes. A link in
/// place of one would take a read or a write out of the run folder.
const RULES_FILES: [&str; 5] = [
    "rules.md",
    ARCHIVE_FILE,
    RULES_LOCK,
    WAITING_FILE,
    APPROVED_FILE,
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

/// Prints the kept lines of `rules.md`, a count line, then a warning
/// per rule it could not check. Each live rule gets its number, counted
/// from 1 in file order, in place of its `- `. With `prune`, it moves the ended
/// rules to `rules-archive.md` and prints how many it moved, then the warnings.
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
