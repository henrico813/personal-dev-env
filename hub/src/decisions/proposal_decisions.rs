//! Runs the user's decision on a proposal, for `hub proposal`.
//! Read `accept_proposal` first. It is the one function here that
//! writes a card, so it refuses a card that changed since the
//! proposal was made.

use std::fs;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde_json::{Value, json};

use super::waits::{ProposalLogEntry, log_proposal_decision};
use crate::external::cards::Stage;
use crate::sessions::facts::find_own_name;
use crate::shared::proposals::{
    Decline, Proposal, ProposalKind, ProposalLock, ProposalState, ProposalStore, format_card_text,
    parse_card_text,
};
use crate::shared::run_folder::write_file_whole;
use crate::shared::{HubError, Outcome, Tools};

/// What accept prints for a card that was edited, or left draft,
/// after the proposal was made.
const CARD_CHANGED: &str = "card changed since the proposal";

/// What a decision prints while `hub groom` holds the store's lock.
const STORE_BUSY: &str = "hub groom is saving proposals; try again";

/// The parts of a wait-log line that only some decisions have.
#[derive(Default)]
struct LogDetails {
    reason: Option<String>,
    answer: Option<String>,
    old_text: Option<String>,
}

/// Writes an accepted proposal to its card, or makes the new card,
/// then removes the proposal. `to_todo` also releases a rewritten
/// draft to todo.
///
/// # Errors
///
/// `HubError::NotDone` with `no proposal ID` when no proposal has that
/// ID. `HubError::NotDone` with `card changed since the proposal` when
/// the card's text differs from what the groomer read, the card is no
/// longer a draft, or the proposal is already stale. The proposal is
/// then marked stale and no card is written. `HubError::NotDone` with
/// `a new card stays a draft; accept it without --to-todo` for
/// `to_todo` on a suggested new card. `HubError::NotDone` with `hub
/// groom is saving proposals; try again` while `hub groom` holds the
/// store, and `HubError::PartlyDone` when the card was rewritten and
/// `card` refused the move to todo.
pub fn accept_proposal(
    tools: &Tools<'_>,
    id: &str,
    to_todo: bool,
    now: Timestamp,
) -> Result<Outcome, HubError> {
    let store = ProposalStore::new(tools.state_folder);
    // Held to the end, so two accepts of one new card cannot both
    // find no made card and make two.
    let _lock = take_store_lock(&store)?;
    let proposal = find_proposal(&store, id)?;
    let is_new_card = proposal.kind == ProposalKind::NewCard;
    let moves_new_card = is_new_card && to_todo;
    if moves_new_card {
        return Err(HubError::NotDone(
            "a new card stays a draft; accept it without --to-todo".to_owned(),
        ));
    }
    if is_new_card {
        return accept_new_card(tools, &store, proposal, now);
    }
    accept_refinement(tools, &store, &proposal, to_todo, now)
}

/// Replaces the text of a waiting proposal with the card text in
/// `file`. The ID, both hashes, the evidence and the project stay.
///
/// # Errors
///
/// `HubError::NotDone` when `file` has no title, Context or
/// criterion, holds a line hub would drop, or changes the title of a
/// refinement, which an accept never writes. Also while `hub groom`
/// holds the store. The proposal then stays as it was.
pub fn edit_proposal(
    tools: &Tools<'_>,
    id: &str,
    file: &Path,
    now: Timestamp,
) -> Result<Outcome, HubError> {
    let store = ProposalStore::new(tools.state_folder);
    let _lock = take_store_lock(&store)?;
    let saved = find_proposal(&store, id)?;
    let text = fs::read_to_string(file).map_err(|source| HubError::File {
        path: file.to_owned(),
        source,
    })?;
    let edited = parse_card_text(&text)?;
    let is_refinement = saved.kind == ProposalKind::Refinement;
    let title_changed = edited.title != saved.title;
    if is_refinement && title_changed {
        return Err(refuse_title_change(&saved));
    }
    let proposal = Proposal {
        title: edited.title,
        context: edited.context,
        acceptance_criteria: edited.acceptance_criteria,
        checks: edited.checks,
        ..saved
    };
    store.save(&proposal)?;
    log_decision(tools, now, &proposal, "edited", LogDetails::default())?;
    Ok(Outcome::from_line(format!("proposal {id} edited")))
}

/// Saves the reason in `declines.jsonl`, so `hub groom` does not
/// suggest the same proposal again, then removes the proposal.
///
/// # Errors
///
/// `HubError::Usage` for an empty reason, and `HubError::NotDone` as
/// `accept_proposal` gives it for an unknown ID or a busy store.
pub fn decline_proposal(
    tools: &Tools<'_>,
    id: &str,
    reason: &str,
    now: Timestamp,
) -> Result<Outcome, HubError> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(HubError::Usage(
            "decline needs a reason, as --reason \"...\"".to_owned(),
        ));
    }
    let store = ProposalStore::new(tools.state_folder);
    let _lock = take_store_lock(&store)?;
    let proposal = find_proposal(&store, id)?;
    let decline = Decline {
        card: proposal.card.clone(),
        title: proposal.title.clone(),
        content_sha256: proposal.content_sha256.clone(),
        goals_sha256: proposal.goals_sha256.clone(),
        reason: reason.to_owned(),
    };
    store.append_decline(&decline, now)?;
    let details = LogDetails {
        reason: Some(reason.to_owned()),
        ..LogDetails::default()
    };
    log_decision(tools, now, &proposal, "declined", details)?;
    store.remove(&proposal.id)?;
    Ok(Outcome::from_line(format!("proposal {id} declined")))
}

/// Returns the waiting proposals in ID order, stale ones left out.
pub fn list_waiting_proposals(tools: &Tools<'_>) -> Result<Vec<Proposal>, HubError> {
    let mut proposals = ProposalStore::new(tools.state_folder).list()?;
    proposals.retain(|proposal| proposal.state == ProposalState::Waiting);
    Ok(proposals)
}

/// Prints the waiting proposals, as one block each or as the JSON
/// list `/qg` reads.
pub fn print_proposal_list(tools: &Tools<'_>, as_json: bool) -> Result<Outcome, HubError> {
    let proposals = list_waiting_proposals(tools)?;
    if as_json {
        let entries: Vec<Value> = proposals
            .iter()
            .map(|proposal| make_list_entry(tools, proposal))
            .collect();
        let text =
            serde_json::to_string_pretty(&entries).expect("a proposal list always serializes");
        return Ok(Outcome::from_line(text));
    }
    if proposals.is_empty() {
        return Ok(Outcome::from_line("no waiting proposals"));
    }
    let mut lines = Vec::new();
    for proposal in &proposals {
        let card = match &proposal.card {
            Some(key) => key.as_str(),
            None => "[NEW CARD]",
        };
        lines.push(format!("{} {card} {}", proposal.id, proposal.title));
        lines.extend(format_card_text(proposal).lines().map(str::to_owned));
        lines.push(String::new());
    }
    lines.pop();
    Ok(Outcome { lines })
}

/// Returns one entry of `hub proposal list --json`. `text` is the
/// card text `hub proposal edit` reads back, and `draft` is the card
/// as it is now, or null for a new card or a card that cannot be read.
fn make_list_entry(tools: &Tools<'_>, proposal: &Proposal) -> Value {
    let draft = proposal
        .card
        .as_ref()
        .and_then(|key| tools.cards.read_card(key).ok())
        .map(|note| {
            json!({
                "context": note.context,
                "acceptance_criteria": note.acceptance_criteria,
            })
        });
    json!({
        "id": proposal.id,
        "kind": proposal.kind,
        "card": proposal.card,
        "title": proposal.title,
        "context": proposal.context,
        "acceptance_criteria": proposal.acceptance_criteria,
        "checks": proposal.checks,
        "evidence": proposal.evidence,
        "text": format_card_text(proposal),
        "draft": draft,
    })
}

/// Takes the store's lock, or refuses at once while `hub groom` holds
/// it through its model call, so `/qg` never waits out its timeout.
fn take_store_lock(store: &ProposalStore) -> Result<ProposalLock, HubError> {
    match store.try_lock()? {
        Some(lock) => Ok(lock),
        None => Err(HubError::NotDone(STORE_BUSY.to_owned())),
    }
}

/// The refusal of an edit that changes a refinement's title, since
/// `card set --from` writes only Context and Acceptance Criteria.
fn refuse_title_change(proposal: &Proposal) -> HubError {
    let key = proposal.card.as_ref().map_or("KEY", |key| key.as_str());
    HubError::NotDone(format!(
        "a rewrite keeps the card's title; use card set {key} title"
    ))
}

/// Returns the proposal with this ID, waiting or stale.
fn find_proposal(store: &ProposalStore, id: &str) -> Result<Proposal, HubError> {
    match store.find(id)? {
        Some(proposal) => Ok(proposal),
        None => Err(HubError::NotDone(format!("no proposal {id}"))),
    }
}

/// Rewrites the draft the proposal names. The card is written before
/// the proposal file is removed, so a failed write loses nothing.
fn accept_refinement(
    tools: &Tools<'_>,
    store: &ProposalStore,
    proposal: &Proposal,
    to_todo: bool,
    now: Timestamp,
) -> Result<Outcome, HubError> {
    let (Some(key), Some(expected_sha256)) = (&proposal.card, &proposal.content_sha256) else {
        return Err(HubError::NotDone(format!(
            "proposal {} names no card",
            proposal.id
        )));
    };
    let note = tools.cards.read_card(key).map_err(HubError::Card)?;
    let body_sha256 = &note.content_sha256;
    let card_changed = body_sha256 != expected_sha256;
    // A move out of draft keeps the text and its hash, so check the
    // stage too; a worker may have started.
    let is_draft = note.stage == Some(Stage::Draft);
    let is_stale = proposal.state == ProposalState::Stale;
    if card_changed || !is_draft || is_stale {
        return refuse_stale_proposal(tools, store, proposal, now);
    }
    let file = write_card_file(tools, proposal)?;
    let written = tools.cards.replace_context_and_criteria(key, &file);
    // A failed remove leaves only a scratch file in the state folder.
    let _ = fs::remove_file(&file);
    written.map_err(HubError::Card)?;
    let answer = if to_todo { "todo" } else { "draft" };
    let details = LogDetails {
        reason: None,
        answer: Some(answer.to_owned()),
        old_text: Some(format!(
            "## Context\n{}\n\n## Acceptance Criteria\n{}",
            note.context.trim(),
            note.acceptance_criteria.trim()
        )),
    };
    log_decision(tools, now, proposal, "accepted", details)?;
    store.remove(&proposal.id)?;
    let name = key.as_str();
    let done = format!("{name} rewritten and kept as a draft");
    if !to_todo {
        return Ok(Outcome::from_line(done));
    }
    // The proposal is gone by now, so a refused move cannot make the
    // next accept say the card changed.
    match tools.cards.move_to_todo(key) {
        Ok(()) => Ok(Outcome::from_line(format!(
            "{name} rewritten and moved to todo"
        ))),
        Err(error) => Err(HubError::PartlyDone {
            done,
            error: Box::new(HubError::Card(error)),
        }),
    }
}

/// Marks the proposal stale, logs the refusal and returns it.
fn refuse_stale_proposal(
    tools: &Tools<'_>,
    store: &ProposalStore,
    proposal: &Proposal,
    now: Timestamp,
) -> Result<Outcome, HubError> {
    let stale = Proposal {
        state: ProposalState::Stale,
        ..proposal.clone()
    };
    store.save(&stale)?;
    log_decision(tools, now, proposal, "stale", LogDetails::default())?;
    Err(HubError::NotDone(CARD_CHANGED.to_owned()))
}

/// Makes the suggested card as a draft. The new key is saved in the
/// proposal before the file is removed, so an accept run again after
/// the save only removes the file.
fn accept_new_card(
    tools: &Tools<'_>,
    store: &ProposalStore,
    mut proposal: Proposal,
    now: Timestamp,
) -> Result<Outcome, HubError> {
    if let Some(key) = &proposal.made_card {
        store.remove(&proposal.id)?;
        return Ok(Outcome::from_line(format!(
            "{} was already made; proposal removed",
            key.as_str()
        )));
    }
    let file = write_card_file(tools, &proposal)?;
    let created = tools.cards.create_draft_card(&proposal.project, &file);
    let _ = fs::remove_file(&file);
    let key = created.map_err(HubError::Card)?;
    proposal.made_card = Some(key.clone());
    store.save(&proposal)?;
    let details = LogDetails {
        answer: Some(key.as_str().to_owned()),
        ..LogDetails::default()
    };
    log_decision(tools, now, &proposal, "accepted", details)?;
    store.remove(&proposal.id)?;
    Ok(Outcome::from_line(format!(
        "{} made as a draft",
        key.as_str()
    )))
}

/// Writes the proposal as card text to a scratch file in the state
/// folder for `card` to read, since the hub writes no vault file.
fn write_card_file(tools: &Tools<'_>, proposal: &Proposal) -> Result<PathBuf, HubError> {
    let file = tools
        .state_folder
        .join("hub")
        .join(format!("proposal-{}.md", proposal.id));
    write_file_whole(&file, &format_card_text(proposal))?;
    Ok(file)
}

/// Adds the decision to the wait log with the session that ran the
/// command, or `unknown` in the user's own shell.
fn log_decision(
    tools: &Tools<'_>,
    now: Timestamp,
    proposal: &Proposal,
    event: &'static str,
    details: LogDetails,
) -> Result<(), HubError> {
    let by = find_own_name(tools);
    let entry = ProposalLogEntry {
        event,
        proposal_id: &proposal.id,
        title: &proposal.title,
        by: &by,
        reason: details.reason,
        answer: details.answer,
        old_text: details.old_text,
    };
    log_proposal_decision(tools.state_folder, now, &entry)
}
