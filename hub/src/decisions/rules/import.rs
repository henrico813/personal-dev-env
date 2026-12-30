//! Does the work of `hub rules import`. With an old run folder,
//! `copy_approved_rules` copies the rules the user approved there and
//! asks nothing. With none, the `change` module asks the user once
//! about `find_unapproved_rules`.

use std::path::Path;

use jiff::civil::Date;

use super::approval_adapter::{
    USE_RUN_FOLDER, check_files_are_plain, count_line_copies, open_hub_folder,
};
use super::{
    ARCHIVE_FILE, RULE_START, RULES_LOCK, hash_line, read_approved_hashes, sort_rules,
    write_approved_hashes,
};
use crate::shared::Outcome;
use crate::shared::run_folder::{RunFolder, take_file_lock, write_file_whole};
use crate::shared::{HubError, Tools};

/// Takes the place of `USE_RUN_FOLDER` in the refusal of the old run folder.
const NAME_OLD_FOLDER: &str = "Name an old hub's run folder after hub rules import.";

/// Copies each live rule the user approved in the old run folder at `old`
/// into the run folder `new`, with its approval, and asks the user nothing.
/// The output counts the copied rules and the ones left out, by reason.
///
/// A rule that `rules-archive.md` of `new` holds is left out, unless the user
/// approved it here again. The user ended or changed it in this run, and that
/// later answer wins over the old approval.
///
/// # Errors
/// Returns `HubError::Usage`, and copies nothing, when either folder is one
/// that `hub approval` would refuse to change, or when `rules-approved.json`
/// of either is damaged.
pub fn copy_approved_rules(
    tools: &Tools<'_>,
    old: &Path,
    new: &RunFolder,
    today: Date,
) -> Result<Outcome, HubError> {
    let old = open_hub_folder(old, tools.runs_folder)
        .map_err(|reason| HubError::Usage(reason.replace(USE_RUN_FOLDER, NAME_OLD_FOLDER)))?;
    check_files_are_plain(&old).map_err(HubError::Usage)?;
    let new = open_hub_folder(new.path(), tools.runs_folder).map_err(HubError::Usage)?;
    check_files_are_plain(&new).map_err(HubError::Usage)?;
    let old_rules = sort_rules(&old.read_optional_file("rules.md")?, tools, today);
    let old_approved = read_approved_hashes(&old)?;
    let _lock = take_file_lock(&new.path().join(RULES_LOCK))?;
    let text = new.read_optional_file("rules.md")?;
    let mut lines: Vec<&str> = text.lines().collect();
    let mut approved = read_approved_hashes(&new)?;
    let archive = new.read_optional_file(ARCHIVE_FILE)?;
    let (mut copied, mut held, mut unapproved, mut taken_out) = (0, 0, 0, 0);
    let old_live_rules = old_rules
        .kept
        .iter()
        .filter(|line| line.starts_with(RULE_START));
    for line in old_live_rules {
        let hash = hash_line(line);
        let holds_line = lines.contains(&line.as_str());
        let holds_hash = approved.contains(&hash);
        if holds_line && holds_hash {
            held += 1;
        } else if !old_approved.contains(&hash) {
            unapproved += 1;
        } else if count_line_copies(&archive, line) > 0 {
            taken_out += 1;
        } else {
            // This run may hold the line with no hash, such as one copied by
            // hand, so only the part it lacks is added.
            if !holds_line {
                lines.push(line);
            }
            approved.insert(hash);
            copied += 1;
        }
    }
    if copied > 0 {
        // The rules come first, so a failure between the two writes leaves a
        // rule with no approval, never an approval of a line not written.
        let new_text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        write_file_whole(&new.path().join("rules.md"), &new_text)?;
        write_approved_hashes(&new, &approved)?;
    }
    let mut printed = vec![format!(
        "copied {} that the user approved in {}; the user was not asked",
        format_rule_count(copied),
        old.path().display()
    )];
    let left_out = [
        (held, "already held here with an approval"),
        (
            unapproved,
            "not approved there. To keep one, run hub rules add with its text, which \
             asks the user. If rules.md here already holds it, run hub rules import with \
             no RUN instead.",
        ),
        (old_rules.ended.len(), "ended there"),
        (
            taken_out,
            "ended or changed by the user in this run. To bring one back, run hub rules \
             add with its text, which asks the user. If rules.md holds it again, run \
             hub rules import with no RUN instead.",
        ),
    ];
    for (count, reason) in left_out {
        if count > 0 {
            printed.push(format!("left out {}, {reason}", format_rule_count(count)));
        }
    }
    Ok(Outcome { lines: printed })
}

/// Returns a count with its noun, such as `1 rule` or `2 rules`.
fn format_rule_count(count: usize) -> String {
    let noun = if count == 1 { "rule" } else { "rules" };
    format!("{count} {noun}")
}

/// Returns each rule of `rules.md` that has no hash in `rules-approved.json`,
/// once and in file order. An ended rule counts too, since it stays in
/// `rules.md` until a prune.
pub(super) fn find_unapproved_rules(run: &RunFolder) -> Result<Vec<String>, HubError> {
    let text = run.read_optional_file("rules.md")?;
    let approved = read_approved_hashes(run)?;
    let mut unapproved: Vec<String> = Vec::new();
    for line in text.lines().filter(|line| line.starts_with(RULE_START)) {
        let is_approved = approved.contains(&hash_line(line));
        let is_listed = unapproved.iter().any(|listed| listed == line);
        if !is_approved && !is_listed {
            unapproved.push(line.to_owned());
        }
    }
    Ok(unapproved)
}
