//! Lets a card reach in-review only after checks and review.
//! Both must have run on the tree its worktree holds. Read
//! `verify_gate` first, which `hub gate verify` runs in the card's
//! worktree. The record it saves is in `shared/gate_record.rs`.

pub(crate) mod check_profile;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;

use jiff::Timestamp;

use self::check_profile::ProfileRead;
use crate::external::cards::{CardError, CardKey, Stage};
use crate::external::git::{self, GitError};
use crate::sessions::facts;
use crate::shared::events::{self, Event, EventKind, ReviewVerdict};
use crate::shared::gate_record::{
    self, GateRead, GateRecord, MAX_CORRECTION_ROUNDS, OverrideNote, ReviewRecord, VerifyRecord,
};
use crate::shared::run_folder::RunFolder;
use crate::shared::{HubError, Outcome, Tools};

/// The widest line a check's result takes, Herdr's popup width.
const LINE_WIDTH: usize = 40;

/// How many characters of a tree hash or commit ID a line shows.
const SHORT_ID: usize = 12;

/// Where `verify_gate` runs, and what it reads besides the tools.
pub struct VerifyCall<'a> {
    pub key: &'a CardKey,
    /// The folder the command runs in, which must be in a linked
    /// worktree.
    pub folder: &'a Path,
    /// `hub-factory.toml`, which holds each project's check profile.
    pub factory_file: &'a Path,
    pub now: Timestamp,
    /// Holds a caught SIGINT, SIGTERM or SIGHUP.
    pub stop: &'a AtomicUsize,
}

/// What `promote_card` moves, and the user's choices for the move.
pub struct PromoteCall<'a> {
    pub key: &'a CardKey,
    /// `hub-factory.toml`, which holds each project's check profile.
    pub factory_file: &'a Path,
    pub now: Timestamp,
    /// The user's reason to move the card past the gate.
    pub override_reason: Option<&'a str>,
    /// The reason `card` logs when it lets the move past the in-review
    /// limit.
    pub why: Option<&'a str>,
}

/// A promote rule that fails, in the order `find_refusal` checks them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GateRefusal {
    ChecksNotPassed,
    NoApprovedReview,
    ReviewerIsWorker,
    AnswerNotUsed,
}

/// The last line of a move that `card` refused after the gate passed.
const PROMOTE_AGAIN: &str = "the gate stays passed; promote again";

/// Runs the checks of the card's project in its worktree and saves
/// the result with the commit and tree of `HEAD`. The caller joins the
/// record's workers first, so it can never review the card.
///
/// Nothing is written when the profile is missing or broken, or the
/// worktree is wrong or dirty. A caught signal stops the running check
/// and leaves `verify` as it was.
///
/// # Errors
///
/// `HubError::NotDone`, exit 3, when it refuses or a check failed.
/// `HubError::Exited` with code 1 after a caught signal.
pub fn verify_gate(
    tools: &Tools<'_>,
    run: &RunFolder,
    call: &VerifyCall<'_>,
) -> Result<Outcome, HubError> {
    let key = call.key;
    let refuse = |lines: &[String]| make_refusal(key, "verify refused", lines);
    let project = tools.cards.read_card(key)?.project;
    let profile = match check_profile::read_check_profile(call.factory_file, &project)? {
        ProfileRead::Found(profile) => profile,
        ProfileRead::NoGate => {
            let lines = ["no check profile", "no gate: promote moves the card"];
            return Err(refuse(&lines.map(str::to_owned)));
        }
        ProfileRead::Broken(lines) => return Err(refuse(&lines)),
    };
    let worktree = find_own_worktree(call.folder)?;
    let Some(worktree) = worktree else {
        let lines = ["not in a worktree", "run it in the card's worktree"];
        return Err(refuse(&lines.map(str::to_owned)));
    };
    match gate_record::find_gate_record(tools.state_folder, key)? {
        GateRead::Broken(path) => {
            let lines = [
                "gate record does not parse".to_owned(),
                path.display().to_string(),
            ];
            return Err(refuse(&lines));
        }
        GateRead::Found(record) => {
            let first = record.worktree.filter(|first| *first != worktree);
            if let Some(first) = first.filter(|first| first.is_dir()) {
                let lines = [
                    "gated on another worktree".to_owned(),
                    first.display().to_string(),
                    "run hub gate verify there".to_owned(),
                ];
                return Err(refuse(&lines));
            }
        }
        GateRead::Missing => {}
    }
    let before = read_head(&worktree)?;
    if before.dirty {
        return Err(refuse_dirty_worktree(key));
    }
    let caller = facts::find_own_agent(tools, tools.own_session)?.name;
    gate_record::update_gate_record(tools.state_folder, key, |record| {
        let record = record.get_or_insert_with(GateRecord::default);
        if !record.workers.contains(&caller) {
            record.workers.push(caller.clone());
        }
        record.worktree = Some(worktree.clone());
        Ok(())
    })?;
    let mut notes = remove_finished_records(tools, key);
    let log = gate_record::find_check_log(tools.state_folder, key);
    let Some(runs) = check_profile::run_checks(&profile, &worktree, &log, call.stop)? else {
        return Err(HubError::Exited {
            code: 1,
            next_step: format!(
                "{} verify stopped by a signal; no result saved",
                key.as_str()
            ),
        });
    };
    let after = read_head(&worktree)?;
    let head_moved = after.commit != before.commit || after.tree_hash != before.tree_hash;
    let changed = head_moved || after.dirty;
    let failed_count = runs.iter().filter(|run| run.exit != 0).count();
    let passed = !changed && failed_count == 0;
    let check_lines: Vec<String> = runs.iter().map(describe_check).collect();
    let check_count = runs.len();
    let verify = VerifyRecord {
        commit_sha: before.commit,
        tree_hash: before.tree_hash.clone(),
        checks: runs,
        passed,
        at: call.now,
    };
    // Reads the record again under the lock, so a worker or an answer
    // time written during the checks stays.
    gate_record::update_gate_record(tools.state_folder, key, |record| {
        record.get_or_insert_with(GateRecord::default).verify = Some(verify);
        Ok(())
    })?;
    let event = Event {
        at: call.now,
        kind: EventKind::ChecksRan {
            card: key.clone(),
            tree_hash: before.tree_hash.clone(),
            passed,
        },
    };
    events::append_event(run, &event)?;
    if changed {
        let lines = [
            "files changed during the checks",
            "commit, then run it again",
        ];
        return Err(add_notes(
            make_refusal(key, "gate.checks", &lines.map(str::to_owned)),
            &notes,
        ));
    }
    if failed_count > 0 {
        let lines = [
            format!("{failed_count} of {check_count} checks failed"),
            log.display().to_string(),
        ];
        return Err(add_notes(make_refusal(key, "gate.checks", &lines), &notes));
    }
    let mut lines = check_lines;
    lines.push(format!(
        "{} verified {}",
        key.as_str(),
        cut_id(&before.tree_hash)
    ));
    lines.append(&mut notes);
    Ok(Outcome { lines })
}

/// Saves the verdict of the caller's newest report with a review block
/// as the card's review, with the tree of the commit that report names.
/// A change request counts a correction round. A report no newer than
/// the saved review, such as the same report again, changes nothing.
///
/// It refuses one of the card's workers, a card with no verify, and a
/// report from unsaved changes or with no full commit ID of the card's
/// worktree. It never makes a record.
///
/// # Errors
///
/// `HubError::NotDone`, exit 3, when it refuses.
pub fn record_review(
    tools: &Tools<'_>,
    run: &RunFolder,
    key: &CardKey,
    now: Timestamp,
) -> Result<Outcome, HubError> {
    let refuse = |lines: &[&str]| {
        let lines: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
        make_refusal(key, "review refused", &lines)
    };
    let no_verify = ["no verify yet", "the worker runs hub gate verify"];
    let record = match gate_record::find_gate_record(tools.state_folder, key)? {
        GateRead::Broken(path) => {
            let lines = [
                "gate record does not parse".to_owned(),
                path.display().to_string(),
            ];
            return Err(make_refusal(key, "review refused", &lines));
        }
        GateRead::Missing => None,
        GateRead::Found(record) => Some(*record),
    };
    let Some(record) = record.filter(|record| record.verify.is_some()) else {
        return Err(refuse(&no_verify));
    };
    let caller = facts::find_own_agent(tools, tools.own_session)?.name;
    if record.workers.contains(&caller) {
        let lines = ["reviewer is the worker", "start a separate review session"];
        return Err(make_refusal(
            key,
            "gate.reviewer",
            &lines.map(str::to_owned),
        ));
    }
    let memory = events::load_memory(run)?;
    let Some(reported) = memory.reviews.get(&caller) else {
        return Err(refuse(&[
            "no review in your newest report",
            "add a review block, report again",
        ]));
    };
    if reported.dirty {
        return Err(refuse(&[
            "review came from unsaved changes",
            "commit, review and report again",
        ]));
    }
    let commit = reported.review.commit.as_deref().unwrap_or_default();
    if !git::is_full_commit_id(commit) {
        return Err(refuse(&[
            "review names no full commit ID",
            "name the reviewed commit in full",
        ]));
    }
    let Some(worktree) = record.worktree.clone() else {
        return Err(refuse_missing_worktree(key));
    };
    // A gone folder gives the same refusal as a commit the repository
    // lacks.
    let tree = git::find_commit_tree(&worktree, commit)
        .map_err(|error| wrap_git_error(&worktree, error))?;
    let Some(tree_hash) = tree else {
        return Err(refuse(&[
            "reviewed commit not in the card's worktree",
            "name the commit that was reviewed",
        ]));
    };
    let verdict = reported.review.verdict;
    let review = ReviewRecord {
        session: caller.clone(),
        verdict,
        commit: commit.to_owned(),
        tree_hash: tree_hash.clone(),
        p0: reported.review.p0,
        p1: reported.review.p1,
        at: reported.at,
    };
    let saved_limit = gate_record::update_gate_record(tools.state_folder, key, |record| {
        let Some(record) = record else {
            return Err(refuse(&no_verify));
        };
        // An older report, such as one another reviewer's newer review
        // replaced, must not undo that review or count a round. This reads
        // the record under the lock, so a review saved meanwhile counts.
        let is_repeat = record
            .review
            .as_ref()
            .is_some_and(|saved| review.at <= saved.at);
        if is_repeat {
            return Ok(None);
        }
        if verdict == ReviewVerdict::ChangesRequested {
            record.correction_rounds = record.correction_rounds.saturating_add(1);
        }
        record.previous_review = record.review.replace(review);
        Ok(Some((
            gate_record::is_at_correction_limit(record),
            record.correction_rounds,
        )))
    })?;
    let Some((at_limit, rounds)) = saved_limit else {
        return Ok(Outcome {
            lines: vec![format!("{} review already recorded", key.as_str())],
        });
    };
    let saved = Event {
        at: now,
        kind: EventKind::ReviewRecorded {
            card: key.clone(),
            session: caller,
            verdict,
            tree_hash: tree_hash.clone(),
        },
    };
    events::append_event(run, &saved)?;
    let mut lines = vec![
        format!("{} review saved", key.as_str()),
        format!("{} on {}", name_verdict(verdict), cut_id(&tree_hash)),
    ];
    if at_limit {
        let limit = Event {
            at: now,
            kind: EventKind::CorrectionLimitReached {
                card: key.clone(),
                rounds,
            },
        };
        events::append_event(run, &limit)?;
        lines.push("correction limit reached".to_owned());
    }
    Ok(Outcome { lines })
}

/// Moves an active card to in-review when `gate.clean` and the four
/// promote rules hold for the tree of `HEAD` in the record's worktree.
/// It runs from any folder. The rounds go back to 0 before the move, so
/// a failed write never leaves a moved card at its limit.
///
/// An override, or a project with no check profile, moves the card with
/// a card note and checks no gate rule.
///
/// # Errors
///
/// `HubError::NotDone`, exit 3, with the first gate rule that fails,
/// for a card that is not active, and when `card` refuses the move.
pub fn promote_card(
    tools: &Tools<'_>,
    run: &RunFolder,
    call: &PromoteCall<'_>,
) -> Result<Outcome, HubError> {
    let key = call.key;
    let card = tools.cards.read_card(key)?;
    // `card move` would also move a done card back, override or not.
    if card.stage != Some(Stage::Active) {
        let stage = card.stage.map_or("an unknown stage", Stage::as_str);
        let lines = [
            format!("not active ({stage})"),
            "only an active card is promoted".to_owned(),
        ];
        return Err(make_refusal(key, "promote refused", &lines));
    }
    if let Some(reason) = call.override_reason {
        return override_gate(tools, run, call, reason);
    }
    match check_profile::read_check_profile(call.factory_file, &card.project)? {
        ProfileRead::Found(_) => {}
        ProfileRead::NoGate => {
            move_card_to_review(tools, call, "promote again")?;
            add_note_after_move(tools, key, "no gate for this project")?;
            let line = format!("{} moved to in-review (no gate)", key.as_str());
            return Ok(Outcome::from_line(line));
        }
        ProfileRead::Broken(lines) => return Err(make_refusal(key, "promote refused", &lines)),
    }
    let record = match gate_record::find_gate_record(tools.state_folder, key)? {
        GateRead::Broken(path) => {
            let lines = [
                "gate record does not parse".to_owned(),
                path.display().to_string(),
            ];
            return Err(make_refusal(key, "promote refused", &lines));
        }
        GateRead::Missing => None,
        GateRead::Found(record) => Some(*record),
    };
    let Some(record) = record.filter(|record| record.verify.is_some()) else {
        let no_verify = GateRecord::default();
        return Err(describe_refusal(
            key,
            &no_verify,
            "",
            GateRefusal::ChecksNotPassed,
        ));
    };
    // The tree is read in the record's worktree, never in the folder
    // promote runs in.
    let Some(worktree) = record.worktree.clone() else {
        return Err(refuse_missing_worktree(key));
    };
    let head = read_head(&worktree)?;
    if head.dirty {
        return Err(refuse_dirty_worktree(key));
    }
    let memory = events::load_memory(run)?;
    let answered_after_report = is_answer_unused(&record, &memory.plain_reports);
    if let Some(refusal) = find_refusal(&record, &head.tree_hash, answered_after_report) {
        return Err(describe_refusal(key, &record, &head.tree_hash, refusal));
    }
    gate_record::update_gate_record(tools.state_folder, key, |record| {
        if let Some(record) = record {
            clear_correction_rounds(record);
        }
        Ok(())
    })?;
    move_card_to_review(tools, call, PROMOTE_AGAIN)?;
    append_promoted(run, call, Some(head.tree_hash), false)?;
    Ok(Outcome::from_line(format!(
        "{} moved to in-review",
        key.as_str()
    )))
}

/// Prints the card's gate record, then each of the seven gate rules
/// with `ok` or `fail` and why, such as `fail gate.checks   other tree`.
/// It writes nothing, so a worker or the user may run it at any time.
/// With no check profile it prints only `KEY no gate: no check profile`.
///
/// # Errors
///
/// `HubError::NotDone`, exit 3, when the profile or the record does not
/// parse.
pub fn print_gate_rules(
    tools: &Tools<'_>,
    run: &RunFolder,
    key: &CardKey,
    factory_file: &Path,
) -> Result<Outcome, HubError> {
    let card = tools.cards.read_card(key)?;
    match check_profile::read_check_profile(factory_file, &card.project)? {
        ProfileRead::Found(_) => {}
        ProfileRead::NoGate => {
            let line = format!("{} no gate: no check profile", key.as_str());
            return Ok(Outcome::from_line(line));
        }
        ProfileRead::Broken(lines) => return Err(make_refusal(key, "check refused", &lines)),
    }
    let record = match gate_record::find_gate_record(tools.state_folder, key)? {
        GateRead::Broken(path) => {
            let lines = [
                "gate record does not parse".to_owned(),
                path.display().to_string(),
            ];
            return Err(make_refusal(key, "check refused", &lines));
        }
        GateRead::Missing => GateRecord::default(),
        GateRead::Found(record) => *record,
    };
    let mut lines = vec![format!("{} gate", key.as_str())];
    let head = match &record.worktree {
        Some(worktree) => {
            let head = read_head(worktree)?;
            lines.push("worktree".to_owned());
            lines.push(worktree.display().to_string());
            lines.push(format!("head   {}", cut_id(&head.tree_hash)));
            Some(head)
        }
        None => {
            lines.push("worktree none".to_owned());
            None
        }
    };
    lines.extend(describe_record(&record));
    let memory = events::load_memory(run)?;
    let answered_after_report = is_answer_unused(&record, &memory.plain_reports);
    lines.extend(describe_rules(
        &record,
        head.as_ref(),
        answered_after_report,
    ));
    Ok(Outcome { lines })
}

/// Sets the card's correction rounds back to 0 and drops
/// `previous_review`, so a card stalled at its correction limit gets
/// two more rounds. Only the user runs it.
///
/// # Errors
///
/// `HubError::NotDone`, exit 3, when the record does not parse.
pub fn reset_rounds(tools: &Tools<'_>, key: &CardKey) -> Result<Outcome, HubError> {
    let had_record = gate_record::update_gate_record(tools.state_folder, key, |found| {
        let Some(record) = found else {
            return Ok(false);
        };
        clear_correction_rounds(record);
        Ok(true)
    })?;
    let line = if had_record {
        format!("{} rounds reset to 0", key.as_str())
    } else {
        format!("{} has no gate record; nothing reset", key.as_str())
    };
    Ok(Outcome::from_line(line))
}

/// The record's lines of `hub gate check`, such as
/// `verify 77c0a1b2c3d4 passed` and `rounds 1 of 2`.
fn describe_record(record: &GateRecord) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(verify) = &record.verify {
        let result = if verify.passed { "passed" } else { "failed" };
        lines.push(format!("verify {} {result}", cut_id(&verify.tree_hash)));
    }
    if let Some(review) = &record.review {
        lines.push(format!(
            "review {} {} {}/{}",
            cut_id(&review.tree_hash),
            name_verdict(review.verdict),
            review.p0,
            review.p1
        ));
        lines.push(format!("  by {}", review.session));
    }
    lines.push(format!("workers {}", record.workers.join(" ")));
    lines.push(format!(
        "rounds {} of {MAX_CORRECTION_ROUNDS}",
        record.correction_rounds
    ));
    lines
}

/// One line for each of the seven gate rules, in order. The first five
/// are `gate.clean` and the four promote rules, read as promote reads
/// them. `gate.rounds` and `gate.progress` refuse nothing; they fail
/// when the correction limit ended the fix loop.
fn describe_rules(
    record: &GateRecord,
    head: Option<&HeadState>,
    answered_after_report: bool,
) -> Vec<String> {
    let tree = head.map_or("", |head| head.tree_hash.as_str());
    let clean = match head {
        None => Some("no worktree"),
        Some(head) if head.dirty => Some("unsaved changes"),
        Some(_) => None,
    };
    let checks = match &record.verify {
        _ if have_checks_passed(record, tree) => None,
        None => Some("no verify"),
        Some(verify) if !verify.passed => Some("failed"),
        Some(_) => Some("other tree"),
    };
    let review = match &record.review {
        _ if find_approved_review(record, tree).is_some() => None,
        None => Some("no review"),
        Some(review) if review.verdict != ReviewVerdict::Approved => {
            Some(name_verdict(review.verdict))
        }
        Some(_) => Some("other tree"),
    };
    let by_worker = record
        .review
        .as_ref()
        .is_some_and(|review| record.workers.contains(&review.session));
    let at_limit = gate_record::is_at_correction_limit(record);
    let rounds_used = record.correction_rounds >= MAX_CORRECTION_ROUNDS;
    let rules = [
        ("gate.clean", clean),
        ("gate.checks", checks),
        ("gate.review", review),
        ("gate.reviewer", by_worker.then_some("worker")),
        (
            "gate.answer",
            answered_after_report.then_some("not yet used"),
        ),
        (
            "gate.rounds",
            (at_limit && rounds_used).then_some("limit reached"),
        ),
        (
            "gate.progress",
            (at_limit && !rounds_used).then_some("no progress"),
        ),
    ];
    let describe = |(rule, failure): (&str, Option<&str>)| match failure {
        None => format!("ok   {rule}"),
        Some(why) => format!("fail {rule}   {why}"),
    };
    rules.into_iter().map(describe).collect()
}

/// Moves the card past the gate for the user's REASON. The override is
/// saved in the record first, which it makes when the card has none.
fn override_gate(
    tools: &Tools<'_>,
    run: &RunFolder,
    call: &PromoteCall<'_>,
    reason: &str,
) -> Result<Outcome, HubError> {
    let key = call.key;
    let note = OverrideNote {
        reason: reason.to_owned(),
        by: facts::find_own_name(tools),
        at: call.now,
    };
    gate_record::update_gate_record(tools.state_folder, key, |record| {
        let record = record.get_or_insert_with(GateRecord::default);
        record.override_note = Some(note);
        clear_correction_rounds(record);
        Ok(())
    })?;
    move_card_to_review(tools, call, PROMOTE_AGAIN)?;
    append_promoted(run, call, None, true)?;
    add_note_after_move(tools, key, &format!("gate passed by the user: {reason}"))?;
    let line = format!("{} moved to in-review (override)", key.as_str());
    Ok(Outcome::from_line(line))
}

/// Returns the first of the four promote rules that fails for TREE,
/// the tree of `HEAD` in the card's worktree, or `None` when all hold.
fn find_refusal(
    record: &GateRecord,
    tree: &str,
    answered_after_report: bool,
) -> Option<GateRefusal> {
    if !have_checks_passed(record, tree) {
        return Some(GateRefusal::ChecksNotPassed);
    }
    let Some(review) = find_approved_review(record, tree) else {
        return Some(GateRefusal::NoApprovedReview);
    };
    if record.workers.contains(&review.session) {
        return Some(GateRefusal::ReviewerIsWorker);
    }
    if answered_after_report {
        return Some(GateRefusal::AnswerNotUsed);
    }
    None
}

/// True when the newest verify passed on TREE.
fn have_checks_passed(record: &GateRecord, tree: &str) -> bool {
    record.verify.as_ref().is_some_and(|verify| {
        let same_tree = verify.tree_hash == tree;
        verify.passed && same_tree
    })
}

/// Returns the newest review when it approved TREE.
fn find_approved_review<'a>(record: &'a GateRecord, tree: &str) -> Option<&'a ReviewRecord> {
    let approved_here = |review: &&ReviewRecord| {
        let approved = review.verdict == ReviewVerdict::Approved;
        let same_tree = review.tree_hash == tree;
        approved && same_tree
    };
    record.review.as_ref().filter(approved_here)
}

/// True when `hub answer` saved a time and no worker sent a report with
/// no review block in a later minute, so the worker has not used the
/// answer yet.
fn is_answer_unused(record: &GateRecord, plain_reports: &BTreeMap<String, Timestamp>) -> bool {
    let Some(answered_at) = record.answered_at else {
        return false;
    };
    let answered_minute = cut_to_minute(answered_at);
    let reported_later = record
        .workers
        .iter()
        .filter_map(|worker| plain_reports.get(worker))
        .any(|at| cut_to_minute(*at) > answered_minute);
    !reported_later
}

/// Returns whole minutes since 1970, so two times in one minute match.
fn cut_to_minute(at: Timestamp) -> i64 {
    at.as_second().div_euclid(60)
}

/// Makes the refusal of a promote rule. A fact line follows the text
/// when the saved tree is not `HEAD`'s, such as
/// `checked 77c0a1b2c3d4, now 9d41e5f6a7b8`.
fn describe_refusal(
    key: &CardKey,
    record: &GateRecord,
    tree: &str,
    refusal: GateRefusal,
) -> HubError {
    let compare = |word: &str, saved: &str| {
        let moved = saved != tree;
        moved.then(|| format!("{word} {}, now {}", cut_id(saved), cut_id(tree)))
    };
    let verify_tree = record
        .verify
        .as_ref()
        .map(|verify| verify.tree_hash.as_str());
    let review = record.review.as_ref();
    let (rule, text, fact, hint) = match refusal {
        GateRefusal::ChecksNotPassed => (
            "gate.checks",
            "checks not passed on this tree",
            verify_tree.and_then(|saved| compare("checked", saved)),
            format!("run hub gate verify {}", key.as_str()),
        ),
        GateRefusal::NoApprovedReview => (
            "gate.review",
            "no approved review on this tree",
            review.and_then(|review| compare("reviewed", &review.tree_hash)),
            "review again, then hub gate review".to_owned(),
        ),
        GateRefusal::ReviewerIsWorker => (
            "gate.reviewer",
            "reviewer is the worker",
            review.map(|review| review.session.clone()),
            "start a separate review session".to_owned(),
        ),
        GateRefusal::AnswerNotUsed => (
            "gate.answer",
            "answer not yet used",
            None,
            "the worker reports, then promote".to_owned(),
        ),
    };
    let mut lines = vec![text.to_owned()];
    lines.extend(fact);
    lines.push(hint);
    make_refusal(key, rule, &lines)
}

/// Sets the rounds to 0 and drops `previous_review`, so the fix loop
/// starts again after a promote, an override or a reset.
fn clear_correction_rounds(record: &mut GateRecord) {
    record.correction_rounds = 0;
    record.previous_review = None;
}

/// Runs `card move KEY in-review`. When `card` refuses, such as at the
/// stage's limit, it exits 3 with `card`'s message, then HINT.
fn move_card_to_review(
    tools: &Tools<'_>,
    call: &PromoteCall<'_>,
    hint: &str,
) -> Result<(), HubError> {
    match tools.cards.move_to_in_review(call.key, call.why) {
        Err(CardError::Failed(message)) => {
            let lines = [message, hint.to_owned()];
            Err(make_refusal(call.key, "promote refused", &lines))
        }
        moved => moved.map_err(HubError::Card),
    }
}

/// Adds TEXT to the card once it moved, so a failed note still says
/// the move happened.
fn add_note_after_move(tools: &Tools<'_>, key: &CardKey, text: &str) -> Result<(), HubError> {
    tools
        .cards
        .add_note(key, text)
        .map_err(|error| HubError::PartlyDone {
            done: format!("moved {} to in-review", key.as_str()),
            error: Box::new(HubError::Card(error)),
        })
}

/// Appends `CardPromoted`, with no tree after an override.
fn append_promoted(
    run: &RunFolder,
    call: &PromoteCall<'_>,
    tree_hash: Option<String>,
    overridden: bool,
) -> Result<(), HubError> {
    let event = Event {
        at: call.now,
        kind: EventKind::CardPromoted {
            card: call.key.clone(),
            tree_hash,
            overridden,
        },
    };
    events::append_event(run, &event)
}

/// The commit and tree of `HEAD` in a worktree, and whether it holds
/// uncommitted or untracked files.
struct HeadState {
    commit: String,
    tree_hash: String,
    dirty: bool,
}

/// Reads `HEAD` and the dirty flag of a worktree.
fn read_head(worktree: &Path) -> Result<HeadState, HubError> {
    let wrap = |error: GitError| wrap_git_error(worktree, error);
    let commit = git::read_head_commit(worktree).map_err(wrap)?;
    let (tree_hash, dirty) = git::read_tree_hash_and_dirty_flag(worktree).map_err(wrap)?;
    Ok(HeadState {
        commit,
        tree_hash,
        dirty,
    })
}

/// Returns the linked worktree that holds `folder`, or `None` in the
/// main checkout or outside a repository. No key is passed, so a
/// worktree whose branch only names the card does not count.
fn find_own_worktree(folder: &Path) -> Result<Option<PathBuf>, HubError> {
    let worktrees = git::find_card_worktrees(&[folder.to_owned()], None)
        .map_err(|error| wrap_git_error(folder, error))?;
    Ok(worktrees.into_iter().next())
}

/// Removes the record and check log of each card that `card list`
/// gives as done or dropped, except `key`. Returns one line for each
/// removal that failed, which never fails the verify. A failed list
/// removes nothing.
fn remove_finished_records(tools: &Tools<'_>, key: &CardKey) -> Vec<String> {
    let Ok(cards) = tools.cards.list_cards() else {
        return Vec::new();
    };
    let finished = cards.into_iter().filter(|card| {
        let is_finished = matches!(card.stage, Stage::Done | Stage::Dropped);
        is_finished && card.key != *key
    });
    let mut notes = Vec::new();
    for card in finished {
        if let Err(error) = gate_record::delete_gate_record(tools.state_folder, &card.key) {
            notes.push(format!("{} record not removed: {error}", card.key.as_str()));
        }
    }
    notes
}

/// Makes a refusal whose first line is `KEY WORD`, then one line for
/// each of `lines`. WORD is a gate rule, such as `gate.checks`, or
/// `verify refused`.
fn make_refusal(key: &CardKey, word: &str, lines: &[String]) -> HubError {
    HubError::NotDone(format!("{} {word}\n{}", key.as_str(), lines.join("\n")))
}

/// The `gate.clean` refusal that verify and promote share.
fn refuse_dirty_worktree(key: &CardKey) -> HubError {
    let lines = ["worktree has unsaved changes", "commit, then run it again"];
    make_refusal(key, "gate.clean", &lines.map(str::to_owned))
}

/// The `gate.clean` refusal for a record that names no worktree, which
/// review and promote share.
fn refuse_missing_worktree(key: &CardKey) -> HubError {
    let lines = [
        "no worktree in the gate record",
        "run hub gate verify in the worktree",
    ];
    make_refusal(key, "gate.clean", &lines.map(str::to_owned))
}

/// Adds the lines of failed removals after a refusal's own lines.
fn add_notes(refusal: HubError, notes: &[String]) -> HubError {
    match refusal {
        HubError::NotDone(text) if !notes.is_empty() => {
            HubError::NotDone(format!("{text}\n{}", notes.join("\n")))
        }
        other => other,
    }
}

/// Returns `ok CMD` or `failed CMD (exit N)`, with CMD cut to fit 40
/// columns and ended with `~` when cut.
fn describe_check(run: &events::CheckRun) -> String {
    let (start, end) = match run.exit {
        0 => ("ok ".to_owned(), String::new()),
        exit => ("failed ".to_owned(), format!(" (exit {exit})")),
    };
    let room = LINE_WIDTH.saturating_sub(start.len() + end.len());
    let command = if run.cmd.chars().count() > room {
        let kept: String = run.cmd.chars().take(room.saturating_sub(1)).collect();
        format!("{kept}~")
    } else {
        run.cmd.clone()
    };
    format!("{start}{command}{end}")
}

/// Returns a verdict as a report header writes it.
fn name_verdict(verdict: ReviewVerdict) -> &'static str {
    match verdict {
        ReviewVerdict::Approved => "approved",
        ReviewVerdict::ChangesRequested => "changes_requested",
        ReviewVerdict::Blocked => "blocked",
    }
}

/// Returns the first 12 characters of a tree hash or commit ID.
fn cut_id(id: &str) -> &str {
    id.get(..SHORT_ID).unwrap_or(id)
}

/// A git failure exits 1, as every tool failure does.
fn wrap_git_error(folder: &Path, error: GitError) -> HubError {
    HubError::File {
        path: folder.to_owned(),
        source: std::io::Error::other(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree of `HEAD` in the card's worktree.
    const HEAD_TREE: &str = "9d41e5f6a7b8c9d0e1f2";

    /// The tree of an older commit.
    const OLD_TREE: &str = "77c0a1b2c3d4e5f6a7b8";

    /// A record that passes the four promote rules on `HEAD_TREE`, with
    /// passed checks and an approval from a session that is not a worker.
    fn make_passing_record() -> GateRecord {
        let at = Timestamp::UNIX_EPOCH;
        GateRecord {
            workers: vec!["demo-12-fix".to_owned()],
            verify: Some(VerifyRecord {
                commit_sha: "c1".to_owned(),
                tree_hash: HEAD_TREE.to_owned(),
                checks: Vec::new(),
                passed: true,
                at,
            }),
            review: Some(ReviewRecord {
                session: "demo-12-review-1".to_owned(),
                verdict: ReviewVerdict::Approved,
                commit: "c1".to_owned(),
                tree_hash: HEAD_TREE.to_owned(),
                p0: 0,
                p1: 0,
                at,
            }),
            ..GateRecord::default()
        }
    }

    /// Runs CHANGE on the record's verify.
    fn change_verify(record: &mut GateRecord, change: impl FnOnce(&mut VerifyRecord)) {
        if let Some(verify) = record.verify.as_mut() {
            change(verify);
        }
    }

    /// Runs CHANGE on the record's review.
    fn change_review(record: &mut GateRecord, change: impl FnOnce(&mut ReviewRecord)) {
        if let Some(review) = record.review.as_mut() {
            change(review);
        }
    }

    /// Promote must refuse unchecked or unreviewed code, and name the
    /// first rule that fails, so the worker fixes the right thing first.
    #[test]
    fn find_refusal_names_first_failing_rule() {
        type Change = fn(&mut GateRecord);
        let cases: [(&str, Change, bool, GateRefusal); 10] = [
            (
                "no-verify",
                |record| record.verify = None,
                false,
                GateRefusal::ChecksNotPassed,
            ),
            (
                "verify-failed",
                |record| change_verify(record, |verify| verify.passed = false),
                false,
                GateRefusal::ChecksNotPassed,
            ),
            (
                "verify-on-other-tree",
                |record| change_verify(record, |verify| verify.tree_hash = OLD_TREE.to_owned()),
                false,
                GateRefusal::ChecksNotPassed,
            ),
            (
                "no-review",
                |record| record.review = None,
                false,
                GateRefusal::NoApprovedReview,
            ),
            (
                "changes-requested",
                |record| {
                    change_review(record, |review| {
                        review.verdict = ReviewVerdict::ChangesRequested;
                    });
                },
                false,
                GateRefusal::NoApprovedReview,
            ),
            (
                "blocked",
                |record| change_review(record, |review| review.verdict = ReviewVerdict::Blocked),
                false,
                GateRefusal::NoApprovedReview,
            ),
            (
                "approval-on-other-tree",
                |record| change_review(record, |review| review.tree_hash = OLD_TREE.to_owned()),
                false,
                GateRefusal::NoApprovedReview,
            ),
            (
                "reviewer-in-workers",
                |record| record.workers.push("demo-12-review-1".to_owned()),
                false,
                GateRefusal::ReviewerIsWorker,
            ),
            ("answer-not-used", |_| {}, true, GateRefusal::AnswerNotUsed),
            (
                "two-rules-broken",
                |record| {
                    record.verify = None;
                    record.review = None;
                },
                false,
                GateRefusal::ChecksNotPassed,
            ),
        ];

        for (name, change, answered_after_report, expected) in cases {
            let mut record = make_passing_record();
            change(&mut record);

            let refusal = find_refusal(&record, HEAD_TREE, answered_after_report);

            assert_eq!(refusal, Some(expected), "{name}");
        }
    }
}
