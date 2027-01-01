//! Suggests new cards and changes to a project's drafts. With no
//! project named, it grooms each project that lists goals. Read
//! `run_groom` first. It starts the groomer, a model session with only
//! tools that read, and saves each item of the reply that
//! `check_proposal` passes as a proposal.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use jiff::Zoned;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::external::cards::{CardKey, CardNote, Stage};
use crate::external::groomer::GroomRequest;
use crate::sessions::starting::{
    ProjectRow, ask_route_script, format_table_key, list_projects_with_goals, read_project_row,
};
use crate::shared::proposals::{
    Decline, FollowUp, GroomRunLock, Proposal, ProposalKind, ProposalState, ProposalStore,
};
use crate::shared::{HubError, Outcome, Tools};

/// The most proposals that may wait for the user at once.
const MAX_WAITING: usize = 5;
/// The most proposals one run saves.
const MAX_PER_RUN: usize = 3;
const JOB_KIND: &str = "card-groom";
/// The most follow-up notes one bundle holds, oldest first. The rest
/// wait for a later run, so a project left long without a run cannot
/// send the groomer a huge file.
const MAX_NOTES_PER_BUNDLE: usize = 20;
/// The most characters of one note's line in the bundle. A longer
/// line is cut and ends in `...`.
const MAX_NOTE_LINE_CHARS: usize = 1000;

/// The flags of `hub groom`, as `run_groom` takes them.
pub struct GroomOptions<'a> {
    /// The project's name in `hub-projects.toml`, such as `Demo`, or
    /// `None` for each project whose row lists goals.
    pub project: Option<&'a str>,
    /// The most proposals to save, which `MAX_PER_RUN` caps.
    pub max: usize,
    /// Prints each proposal, and saves or removes none.
    pub dry_run: bool,
}

/// One draft the groomer may refine.
struct Draft {
    key: CardKey,
    note: CardNote,
}

/// The proposal rule an item broke.
#[derive(Debug, PartialEq, Eq)]
enum ProposalRefusal {
    Target,
    Fields,
    Title,
    Declined,
}

impl ProposalRefusal {
    /// Returns the proposal rule's name as the refusal line prints it.
    fn as_str(&self) -> &'static str {
        match self {
            ProposalRefusal::Target => "proposal.target",
            ProposalRefusal::Fields => "proposal.fields",
            ProposalRefusal::Title => "proposal.title",
            ProposalRefusal::Declined => "proposal.declined",
        }
    }
}

/// The groomer's reply, `{"proposals": [...]}`. Each item stays JSON
/// until `groom_project` reads it, so one item of the wrong shape is
/// refused alone and does not lose the whole reply.
#[derive(Deserialize)]
struct GroomerReply {
    proposals: Vec<serde_json::Value>,
}

/// One item of the reply, before `check_proposal` checks it.
#[derive(Deserialize)]
struct ReplyItem {
    kind: ProposalKind,
    #[serde(default)]
    card: Option<CardKey>,
    #[serde(default)]
    content_sha256: Option<String>,
    title: String,
    context: String,
    acceptance_criteria: Vec<String>,
    checks: Vec<String>,
    evidence: Vec<String>,
}

/// The titles and cards that a new proposal may not repeat. They are
/// every card's title, and the new-card title or refined card of each
/// proposal that waits or passed earlier in this run. Titles are kept
/// as `normalize_title` gives them.
struct TakenTargets {
    titles: BTreeSet<String>,
    refined_cards: BTreeSet<CardKey>,
}

impl TakenTargets {
    /// Adds the proposal's new-card title or refined card.
    fn add_proposal(&mut self, proposal: &Proposal) {
        match proposal.kind {
            ProposalKind::NewCard => {
                self.titles.insert(normalize_title(&proposal.title));
            }
            ProposalKind::Refinement => {
                if let Some(card) = &proposal.card {
                    self.refined_cards.insert(card.clone());
                }
            }
        }
    }
}

/// Saves up to 3 checked proposals, each a change to one of the
/// project's drafts or a new card. Prints `saved ID KIND CARD: TITLE`
/// for each, and `refused item N: RULE` for each item that broke a
/// proposal rule. A dry run prints `would save` and the proposal's
/// text, and saves, removes or changes no proposal. No run changes a
/// card. It checks only as many items of the reply as it may save,
/// so a refused item uses up one of them. With no project it grooms
/// each project that lists goals, as `groom_every_project` says.
///
/// Each project's groomer also gets the oldest 20 of the project's
/// follow-up notes that no run has consumed. They are marked consumed
/// last, after the project's saves, so a groom that stops early leaves
/// them for the next run. Only the notes the groomer got are marked,
/// so a note saved meanwhile, or past the 20, waits for the next run.
/// A dry run marks none.
///
/// Only one run that saves goes on at a time, and a run that waits
/// for another says so on standard error. A dry run never waits. The
/// proposal lock is held only while the run lists proposals, removes
/// stale ones and saves one project's proposals, never while the
/// groomer works, so another command that takes it waits for one save
/// at most.
///
/// # Errors
///
/// `HubError::NotDone`, before any model runs, for a project with no
/// row or no `goals` and when 5 proposals wait. The same error when
/// the groomer fails, or twice gives a reply that is not the JSON
/// asked for. `HubError::File` when the projects file, a goal note,
/// the routing script, the proposal store or `follow-ups.jsonl`
/// fails, and `HubError::Card` when `card` fails.
/// `HubError::PartlyDone` when the proposals were saved and the
/// notes could not be marked consumed. Its text lists the project's
/// `saved` and `refused` lines, or says `no proposal saved`, and the
/// next run gets the notes again. With no project, a project that
/// fails ends the run in `HubError::PartlyDone` with the lines of the
/// others, or in `HubError::NotDone` when none has lines.
pub fn run_groom(
    tools: &Tools<'_>,
    options: &GroomOptions<'_>,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let Some(project) = options.project else {
        return groom_every_project(tools, options, now);
    };
    let row = read_row_with_goals(tools, project)?;
    let mut run = GroomRun::start(tools, options, now)?;
    let lines = run.groom_project(tools, project, &row, now)?;
    Ok(Outcome { lines })
}

/// Grooms each project whose row lists goals, fewest waiting
/// proposals first, and all of them share one allowance. The sort
/// is stable, so ties keep name order. A project that fails leaves
/// the others to go on.
///
/// # Errors
///
/// `HubError::File` when the projects file cannot be read or does not
/// parse, and each error of `GroomRun::start`. These end the run
/// before any model runs. When a project failed,
/// `HubError::PartlyDone` with the other projects' lines, or
/// `HubError::NotDone` when no project has lines, since a `PartlyDone`
/// with no lines would print `hub: , but ...`.
fn groom_every_project(
    tools: &Tools<'_>,
    options: &GroomOptions<'_>,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let mut projects = list_projects_with_goals(tools.projects_file)?;
    if projects.is_empty() {
        let lines = vec!["no project lists goals".to_owned()];
        return Ok(Outcome { lines });
    }
    let mut run = GroomRun::start(tools, options, now)?;
    projects.sort_by_cached_key(|project| run.count_waiting(project));
    let mut lines = Vec::new();
    let mut failures = Vec::new();
    for project in &projects {
        if run.allowance == 0 {
            lines.push(format!("skipped {project}: no proposals left this run"));
            continue;
        }
        let groomed = read_row_with_goals(tools, project)
            .and_then(|row| run.groom_project(tools, project, &row, now));
        match groomed {
            Ok(project_lines) => {
                lines.push(format!("{project}:"));
                lines.extend(project_lines.iter().map(|line| format!("  {line}")));
            }
            Err(error) => failures.push(format!("{project}: {error}")),
        }
    }
    if failures.is_empty() {
        return Ok(Outcome { lines });
    }
    let error = HubError::NotDone(failures.join("\n"));
    if lines.is_empty() {
        return Err(error);
    }
    Err(HubError::PartlyDone {
        done: lines.join("\n"),
        error: Box::new(error),
    })
}

/// Returns the project's row, or `HubError::NotDone` when it has no
/// row or lists no goals.
fn read_row_with_goals(tools: &Tools<'_>, project: &str) -> Result<ProjectRow, HubError> {
    let Some(row) = read_project_row(tools.projects_file, project)? else {
        return Err(HubError::NotDone(format!(
            "project not mapped: add [project.{}] to {}",
            format_table_key(project),
            tools.projects_file.display()
        )));
    };
    if row.goals.is_empty() {
        return Err(HubError::NotDone(format!("{project} lists no goals")));
    }
    Ok(row)
}

/// What every project of one run shares. `start` sets it up, and each
/// project updates `taken` and `allowance`.
struct GroomRun {
    store: ProposalStore,
    /// Held from the count to the last save, so two runs cannot both
    /// save up to the limit. The proposal lock is taken only for short
    /// reads and saves, never while the groomer works. A dry run takes
    /// neither, since a lock makes the store's folder.
    _run_lock: Option<GroomRunLock>,
    /// The proposals that waited when the run started, with the stale
    /// ones left out. `refresh_after_groomer` drops each one that is
    /// gone and reads the rest again.
    waiting: Vec<Proposal>,
    declines: Vec<Decline>,
    /// Starts with the waiting proposals' targets. Each project adds
    /// every card's title and the proposals it passes, so no project
    /// repeats a title or card that an earlier project took.
    taken: TakenTargets,
    /// How many more proposals the run may save. Each save, or each
    /// `would save` in a dry run, lowers it by one.
    allowance: usize,
    /// A fresh value for each run, so two runs never make the same ID.
    /// An ID also holds the project, since each project's items count
    /// from 0.
    run_id: String,
    dry_run: bool,
}

impl GroomRun {
    /// Takes the run lock, removes the stale proposals and works out
    /// the allowance, before any model runs. A run that waits for
    /// another run's lock first says so on standard error.
    ///
    /// # Errors
    ///
    /// `HubError::NotDone` when 5 proposals wait, and `HubError::File`
    /// when the proposal store's locks, list, stale removal or declines
    /// read fails.
    fn start(tools: &Tools<'_>, options: &GroomOptions<'_>, now: &Zoned) -> Result<Self, HubError> {
        let store = ProposalStore::new(tools.state_folder);
        let run_lock = if options.dry_run {
            None
        } else {
            let say_wait = || eprintln!("hub: another hub groom run is going; waiting for it");
            Some(store.lock_groom_runs(say_wait)?)
        };
        // A file removed between listing the folder and reading it would
        // fail the list, so a run that saves lists under the lock.
        let listed = if options.dry_run {
            store.list()?
        } else {
            let _lock = store.lock()?;
            store.list()?
        };
        let (waiting_proposals, stale_proposals) = split_stale_proposals(tools, listed);
        let removes_stale = !options.dry_run && !stale_proposals.is_empty();
        if removes_stale {
            let _lock = store.lock()?;
            for proposal in &stale_proposals {
                store.remove(&proposal.id)?;
            }
        }
        let waiting = waiting_proposals.len();
        if waiting >= MAX_WAITING {
            return Err(HubError::NotDone(format!("{waiting} proposals wait")));
        }
        let allowance = options.max.min(MAX_PER_RUN).min(MAX_WAITING - waiting);
        let mut taken = TakenTargets {
            titles: BTreeSet::new(),
            refined_cards: BTreeSet::new(),
        };
        for proposal in &waiting_proposals {
            taken.add_proposal(proposal);
        }
        let declines = store.read_declines()?;
        let run_id = format!("{}:{}", now.timestamp().as_nanosecond(), std::process::id());
        Ok(GroomRun {
            store,
            _run_lock: run_lock,
            waiting: waiting_proposals,
            declines,
            taken,
            allowance,
            run_id,
            dry_run: options.dry_run,
        })
    }

    /// Returns how many proposals wait for the project.
    fn count_waiting(&self, project: &str) -> usize {
        let is_project = |proposal: &&Proposal| proposal.project == project;
        self.waiting.iter().filter(is_project).count()
    }

    /// Starts the groomer on the project and saves what passes, up to
    /// the allowance, then returns the project's lines.
    fn groom_project(
        &mut self,
        tools: &Tools<'_>,
        project: &str,
        row: &ProjectRow,
        now: &Zoned,
    ) -> Result<Vec<String>, HubError> {
        let goals = read_goals(&row.goals)?;
        let goals_sha256 = hash_text(&goals);
        let cards = tools.cards.list_cards()?;
        let mut draft_keys = Vec::new();
        let mut done_titles = Vec::new();
        for card in cards.iter().filter(|card| card.project == project) {
            match card.stage {
                Stage::Draft => draft_keys.push(card.key.clone()),
                Stage::Done => done_titles.push(card.title.as_str()),
                _ => {}
            }
        }
        let notes: Result<Vec<CardNote>, _> =
            tools.cards.read_cards(&draft_keys).into_iter().collect();
        let drafts: Vec<Draft> = draft_keys
            .into_iter()
            .zip(notes?)
            .map(|(key, note)| Draft { key, note })
            .collect();
        let card_titles = cards.iter().map(|card| normalize_title(&card.title));
        self.taken.titles.extend(card_titles);
        let mut follow_ups = self.store.list_unconsumed_follow_ups(project)?;
        follow_ups.truncate(MAX_NOTES_PER_BUNDLE);
        let request = GroomRequest {
            model: ask_route_script(tools, JOB_KIND, "opencode-cli")?,
            message: render_message(&row.repo, self.allowance),
            bundle: render_bundle(
                &goals,
                &drafts,
                &self.waiting,
                &self.declines,
                &done_titles,
                &follow_ups,
            ),
        };
        let items = ask_groomer(tools, &request)?;

        let save_lock = if self.dry_run {
            None
        } else {
            Some(self.store.lock()?)
        };
        self.refresh_after_groomer()?;
        let mut lines = Vec::new();
        for (index, value) in items.into_iter().take(self.allowance).enumerate() {
            let number = index + 1;
            let Ok(item) = serde_json::from_value::<ReplyItem>(value) else {
                let rule = ProposalRefusal::Fields.as_str();
                lines.push(format!("refused item {number}: {rule}"));
                continue;
            };
            let proposal = Proposal {
                id: hash_text(&format!("{}:{project}:{index}", self.run_id)),
                kind: item.kind,
                state: ProposalState::Waiting,
                card: item.card,
                content_sha256: item.content_sha256,
                title: item.title,
                context: item.context,
                acceptance_criteria: item.acceptance_criteria,
                checks: item.checks,
                evidence: item.evidence,
                goals_sha256: goals_sha256.clone(),
                project: project.to_owned(),
                created_at: now.timestamp(),
            };
            let refusal = check_proposal(&proposal, &drafts, &self.declines, &self.taken);
            if let Some(refusal) = refusal {
                lines.push(format!("refused item {number}: {}", refusal.as_str()));
                continue;
            }
            self.taken.add_proposal(&proposal);
            let summary = describe_proposal(&proposal);
            if self.dry_run {
                lines.push(format!("would save {summary}"));
                lines.extend(render_proposal_text(&proposal));
            } else {
                self.store.save(&proposal)?;
                lines.push(format!("saved {} {summary}", proposal.id));
            }
            self.allowance -= 1;
        }
        drop(save_lock);
        let marks_notes = !self.dry_run;
        if marks_notes {
            let read_ids: Vec<String> = follow_ups.into_iter().map(|note| note.id).collect();
            let marked = self.store.mark_follow_ups_consumed(&read_ids);
            marked.map_err(|error| HubError::PartlyDone {
                done: if lines.is_empty() {
                    "no proposal saved".to_owned()
                } else {
                    lines.join("; ")
                },
                error: Box::new(error),
            })?;
        }
        Ok(lines)
    }

    /// Reads the declines and the proposals that waited at the start
    /// again, since a proposal's file may have changed while the
    /// groomer worked, such as its title. The targets of those still
    /// there are added to `taken`, and no target is removed. The store
    /// also holds this run's own saves, and in a dry run the stale
    /// proposals, so only proposals that waited at the start are kept.
    fn refresh_after_groomer(&mut self) -> Result<(), HubError> {
        self.declines = self.store.read_declines()?;
        let waited_at_start: BTreeSet<String> = self
            .waiting
            .iter()
            .map(|proposal| proposal.id.clone())
            .collect();
        let still_waiting = self.store.list()?.into_iter();
        let still_waiting = still_waiting.filter(|proposal| waited_at_start.contains(&proposal.id));
        self.waiting = still_waiting.collect();
        for proposal in &self.waiting {
            self.taken.add_proposal(proposal);
        }
        Ok(())
    }
}

/// Returns the first proposal rule the item breaks, checked in the
/// order target, fields, title, declined. `None` means it breaks
/// none. A refinement of a card in `taken` breaks `proposal.target`,
/// and a new card with a title in `taken` breaks `proposal.title`.
fn check_proposal(
    item: &Proposal,
    drafts: &[Draft],
    declines: &[Decline],
    taken: &TakenTargets,
) -> Option<ProposalRefusal> {
    match item.kind {
        ProposalKind::Refinement => {
            let draft = drafts
                .iter()
                .find(|draft| item.card.as_ref() == Some(&draft.key));
            let Some(draft) = draft else {
                return Some(ProposalRefusal::Target);
            };
            if item.content_sha256.as_deref() != Some(draft.note.content_sha256.as_str()) {
                return Some(ProposalRefusal::Target);
            }
            if taken.refined_cards.contains(&draft.key) {
                return Some(ProposalRefusal::Target);
            }
        }
        // The store refuses a new card that names a card, and its
        // error would end the run after earlier items were saved.
        ProposalKind::NewCard => {
            let names_card = item.card.is_some();
            let names_hash = item.content_sha256.is_some();
            if names_card || names_hash {
                return Some(ProposalRefusal::Target);
            }
        }
    }
    let is_blank = |text: &String| text.trim().is_empty();
    let lists = [&item.acceptance_criteria, &item.checks, &item.evidence];
    let has_blank_list = lists.iter().any(|list| list.iter().all(is_blank));
    let has_blank_title = is_blank(&item.title);
    let has_blank_context = is_blank(&item.context);
    if has_blank_title || has_blank_context || has_blank_list {
        return Some(ProposalRefusal::Fields);
    }
    let title = normalize_title(&item.title);
    let is_new_card = item.kind == ProposalKind::NewCard;
    let is_title_taken = taken.titles.contains(&title);
    if is_new_card && is_title_taken {
        return Some(ProposalRefusal::Title);
    }
    let was_declined = declines.iter().any(|decline| {
        let has_same_goals = decline.goals_sha256 == item.goals_sha256;
        let has_same_card = decline.card == item.card;
        let has_same_text = match item.kind {
            ProposalKind::Refinement => decline.content_sha256 == item.content_sha256,
            ProposalKind::NewCard => normalize_title(&decline.title) == title,
        };
        has_same_goals && has_same_card && has_same_text
    });
    if was_declined {
        return Some(ProposalRefusal::Declined);
    }
    None
}

/// Returns the proposals that still wait, then the stale ones, and
/// removes none. It reads only the cards that proposals name.
fn split_stale_proposals(tools: &Tools<'_>, all: Vec<Proposal>) -> (Vec<Proposal>, Vec<Proposal>) {
    let keys: Vec<CardKey> = all
        .iter()
        .filter_map(|proposal| proposal.card.clone())
        .collect();
    let notes: BTreeMap<CardKey, CardNote> = keys
        .iter()
        .cloned()
        .zip(tools.cards.read_cards(&keys))
        .filter_map(|(key, note)| Some((key, note.ok()?)))
        .collect();
    all.into_iter().partition(|proposal| {
        let note = proposal.card.as_ref().and_then(|key| notes.get(key));
        !is_stale(proposal, note)
    })
}

/// Tells whether the proposal no longer fits its card. `note` is
/// `None` for a new card and for a card that could not be read. Such
/// a card keeps its proposal, or a vault that is down for a minute
/// would empty the store.
fn is_stale(proposal: &Proposal, note: Option<&CardNote>) -> bool {
    if proposal.state == ProposalState::Stale {
        return true;
    }
    let Some(note) = note else {
        return false;
    };
    let is_draft = note.stage == Some(Stage::Draft);
    let is_unchanged = proposal.content_sha256.as_deref() == Some(note.content_sha256.as_str());
    !is_draft || !is_unchanged
}

/// Returns the project's goal notes as one text, each under its path,
/// in the row's order.
fn read_goals(paths: &[PathBuf]) -> Result<String, HubError> {
    let mut goals = String::new();
    for path in paths {
        let text = fs::read_to_string(path).map_err(|source| HubError::File {
            path: path.clone(),
            source,
        })?;
        goals.push_str(&format!("## {}\n\n{}\n\n", path.display(), text.trim()));
    }
    Ok(goals)
}

/// Returns the items of the groomer's reply. A reply that is not the
/// JSON asked for gets one more session, and a second one ends the run.
fn ask_groomer(
    tools: &Tools<'_>,
    request: &GroomRequest,
) -> Result<Vec<serde_json::Value>, HubError> {
    for _ in 0..2 {
        let reply = tools.groomer.suggest(request);
        let reply = reply.map_err(|error| HubError::NotDone(error.0))?;
        if let Some(parsed) = parse_reply(&reply) {
            return Ok(parsed.proposals);
        }
    }
    Err(HubError::NotDone(
        "the groomer's reply was not the JSON asked for, twice".to_owned(),
    ))
}

/// Returns the last JSON object in the reply that has the asked shape.
/// A model may write words, or the shape itself, before its answer.
fn parse_reply(reply: &str) -> Option<GroomerReply> {
    let parse_from = |(start, _): (usize, &str)| {
        let mut values = serde_json::Deserializer::from_str(&reply[start..]).into_iter();
        values.next()?.ok()
    };
    reply.match_indices('{').rev().find_map(parse_from)
}

/// Returns the task the groomer is given, which names the repository
/// to read and the reply's JSON shape.
fn render_message(repo: &Path, allowance: usize) -> String {
    format!(
        "You are the groomer of one project's kanban board. You only read, and you \
         reply with JSON. Load the card-writing skill first and follow its rules for \
         a card's title, Context and criteria.\n\
         The attached file holds the project's goals, its draft cards, the proposals \
         that wait for the user, what the user declined and the titles of done cards. \
         Its last part holds follow-up notes, which sessions left about work outside \
         their own cards. Each note names the card of the session that left it, or \
         `no card` for a session with none. A note may be worth a new card. \
         The project's repository is {repo}; read it for evidence.\n\
         Suggest at most {allowance} proposals, the ones that serve the goals most. A \
         proposal is a new card, or a refinement of one draft that changes it only as \
         card-writing allows. Suggest nothing that waits or was declined.\n\
         End your reply with one JSON object of this shape:\n\
         {{\"proposals\": [{{\"kind\": \"refinement\" | \"new_card\", \"card\": KEY, \
         \"content_sha256\": HASH, \"title\": TEXT, \"context\": TEXT, \
         \"acceptance_criteria\": [TEXT], \"checks\": [COMMAND], \
         \"evidence\": [\"path:line\"]}}]}}\n\
         Give card and content_sha256 only for a refinement, as the file gives them \
         for its draft. Leave no other field empty. With nothing to suggest, reply \
         {{\"proposals\": []}}.",
        repo = repo.display()
    )
}

/// Returns the file the groomer reads. Its last part lists the
/// follow-up notes, each with the card it came from, or `no card`.
fn render_bundle(
    goals: &str,
    drafts: &[Draft],
    waiting: &[Proposal],
    declines: &[Decline],
    done_titles: &[&str],
    follow_ups: &[FollowUp],
) -> String {
    let mut bundle = format!("# Goals\n\n{goals}# Draft cards\n\n");
    for draft in drafts {
        let note = &draft.note;
        bundle.push_str(&format!(
            "## {}: {}\n\ncontent_sha256: {}\n\n### Context\n\n{}\n\n\
             ### Acceptance Criteria\n\n{}\n\n### Decisions\n\n{}\n\n",
            draft.key.as_str(),
            note.title,
            note.content_sha256,
            note.context,
            note.acceptance_criteria,
            note.decisions
        ));
    }
    bundle.push_str("# Proposals that wait\n\n");
    for proposal in waiting {
        bundle.push_str(&format!("- {}\n", describe_proposal(proposal)));
    }
    bundle.push_str("\n# Declined\n\n");
    for decline in declines {
        let card = decline.card.as_ref().map_or("new", CardKey::as_str);
        let (title, reason) = (&decline.title, &decline.reason);
        bundle.push_str(&format!("- {card}: {title} ({reason})\n"));
    }
    bundle.push_str("\n# Done cards\n\n");
    for title in done_titles {
        bundle.push_str(&format!("- {title}\n"));
    }
    bundle.push_str("\n# Follow-up notes\n\n");
    if follow_ups.is_empty() {
        bundle.push_str("None.\n");
    }
    for follow_up in follow_ups {
        let source = &follow_up.source_card;
        let card = source.as_ref().map_or("no card", CardKey::as_str);
        let (file, note) = (&follow_up.file_ref, &follow_up.note);
        let line = format!("- {card}, {file}: {note}");
        bundle.push_str(&cut_note_line(&line));
        bundle.push('\n');
    }
    bundle
}

/// Returns the line whole when it fits in `MAX_NOTE_LINE_CHARS`
/// characters, else cut to that length with `...` in place of the cut
/// end.
fn cut_note_line(line: &str) -> String {
    if line.chars().count() <= MAX_NOTE_LINE_CHARS {
        return line.to_owned();
    }
    let kept: String = line.chars().take(MAX_NOTE_LINE_CHARS - 3).collect();
    format!("{kept}...")
}

/// Returns the proposal as `KIND CARD: TITLE`, with `new` for a new
/// card, such as `refinement DEMO-1: Retry failed uploads`.
fn describe_proposal(proposal: &Proposal) -> String {
    let kind = match proposal.kind {
        ProposalKind::Refinement => "refinement",
        ProposalKind::NewCard => "new_card",
    };
    let card = proposal.card.as_ref().map_or("new", CardKey::as_str);
    format!("{kind} {card}: {}", proposal.title)
}

/// Returns the lines a dry run prints under a proposal's summary.
/// Every line of each text is indented two spaces, the later lines of
/// a two-line Context too.
fn render_proposal_text(proposal: &Proposal) -> Vec<String> {
    let mut texts = vec![format!("Context: {}", proposal.context)];
    let parts = [
        ("- [ ]", &proposal.acceptance_criteria),
        ("check:", &proposal.checks),
        ("evidence:", &proposal.evidence),
    ];
    for (label, items) in parts {
        texts.extend(items.iter().map(|text| format!("{label} {text}")));
    }
    let lines = texts.iter().flat_map(|text| text.lines());
    lines.map(|line| format!("  {line}")).collect()
}

/// Returns the title in lowercase with no spaces, so that two titles
/// that differ only in case or spacing compare equal.
fn normalize_title(title: &str) -> String {
    let letters = title.chars().filter(|letter| !letter.is_whitespace());
    letters.flat_map(char::to_lowercase).collect()
}

/// Returns the SHA-256 of the text in lowercase hex.
fn hash_text(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;

    /// A refinement of the draft DEMO-1 that breaks no proposal rule.
    fn make_refinement() -> Proposal {
        Proposal {
            id: "0a".to_owned(),
            kind: ProposalKind::Refinement,
            state: ProposalState::Waiting,
            card: Some("DEMO-1".parse().unwrap()),
            content_sha256: Some("aa11".to_owned()),
            title: "Retry failed uploads".to_owned(),
            context: "Uploads fail on a slow link.".to_owned(),
            acceptance_criteria: vec!["A failed upload retries.".to_owned()],
            checks: vec!["cargo test upload".to_owned()],
            evidence: vec!["src/upload.rs:12".to_owned()],
            goals_sha256: "goals-1".to_owned(),
            project: "Demo".to_owned(),
            created_at: Timestamp::UNIX_EPOCH,
        }
    }

    /// A new card that breaks no proposal rule.
    fn make_new_card() -> Proposal {
        Proposal {
            kind: ProposalKind::NewCard,
            card: None,
            content_sha256: None,
            title: "Show upload progress".to_owned(),
            ..make_refinement()
        }
    }

    /// Checks `item` against the unchanged draft DEMO-1, whose title
    /// `Retry failed uploads` is the only card title, and `declines`.
    fn check_item(item: &Proposal, declines: &[Decline]) -> Option<ProposalRefusal> {
        let note = CardNote {
            content_sha256: "aa11".to_owned(),
            ..CardNote::default()
        };
        let drafts = [Draft {
            key: "DEMO-1".parse().unwrap(),
            note,
        }];
        let taken = TakenTargets {
            titles: BTreeSet::from(["retryfaileduploads".to_owned()]),
            refined_cards: BTreeSet::new(),
        };
        check_proposal(item, &drafts, declines, &taken)
    }

    /// A refinement of a card that is no draft, or that the user edited
    /// since the groomer read it, would overwrite newer text on accept.
    /// A new card that names a card or a hash, even an empty one, would
    /// make `save` end the run after earlier items were saved.
    #[test]
    fn check_proposal_refuses_item_with_wrong_target() {
        let unchanged = make_refinement();
        let mut not_a_draft = make_refinement();
        not_a_draft.card = Some("DEMO-2".parse().unwrap());
        let mut edited_since = make_refinement();
        edited_since.content_sha256 = Some("bb22".to_owned());
        let mut new_card_naming_card = make_new_card();
        new_card_naming_card.card = Some("DEMO-1".parse().unwrap());
        let mut new_card_with_empty_hash = make_new_card();
        new_card_with_empty_hash.content_sha256 = Some(String::new());

        assert_eq!(check_item(&unchanged, &[]), None);
        assert_eq!(check_item(&not_a_draft, &[]), Some(ProposalRefusal::Target));
        assert_eq!(
            check_item(&edited_since, &[]),
            Some(ProposalRefusal::Target)
        );
        assert_eq!(
            check_item(&new_card_naming_card, &[]),
            Some(ProposalRefusal::Target)
        );
        assert_eq!(
            check_item(&new_card_with_empty_hash, &[]),
            Some(ProposalRefusal::Target)
        );
    }

    /// A proposal with no context, criteria, checks or evidence gives
    /// the user nothing to judge, and would make a card no worker can
    /// start.
    #[test]
    fn check_proposal_refuses_blank_fields() {
        let mut no_context = make_refinement();
        no_context.context = " ".to_owned();
        let mut no_criteria = make_refinement();
        no_criteria.acceptance_criteria = Vec::new();
        let mut no_checks = make_refinement();
        no_checks.checks = vec![String::new()];
        let mut no_evidence = make_refinement();
        no_evidence.evidence = Vec::new();

        for item in [no_context, no_criteria, no_checks, no_evidence] {
            assert_eq!(check_item(&item, &[]), Some(ProposalRefusal::Fields));
        }
    }

    /// A new card titled like an existing one, in other case or
    /// spacing, would put the same work on the board twice.
    #[test]
    fn check_proposal_refuses_new_card_title_taken() {
        let mut same_title = make_new_card();
        same_title.title = "retry  FAILED uploads".to_owned();

        assert_eq!(check_item(&make_new_card(), &[]), None);
        assert_eq!(check_item(&same_title, &[]), Some(ProposalRefusal::Title));
    }

    /// The user is not asked twice about what they turned down. A
    /// decline stops matching once the goals change or the user
    /// changes the draft, or a declined draft would never be suggested
    /// again.
    #[test]
    fn check_proposal_refuses_items_matching_a_decline() {
        let declined_draft = Decline {
            card: Some("DEMO-1".parse().unwrap()),
            title: "Retry failed uploads".to_owned(),
            content_sha256: Some("aa11".to_owned()),
            goals_sha256: "goals-1".to_owned(),
            reason: "too large".to_owned(),
        };
        let under_older_goals = Decline {
            goals_sha256: "goals-0".to_owned(),
            ..declined_draft.clone()
        };
        let of_older_text = Decline {
            content_sha256: Some("bb22".to_owned()),
            ..declined_draft.clone()
        };
        let declined_new_card = Decline {
            card: None,
            title: "show  UPLOAD progress".to_owned(),
            content_sha256: None,
            ..declined_draft.clone()
        };
        let (refinement, new_card) = (make_refinement(), make_new_card());
        let refused = || Some(ProposalRefusal::Declined);
        let cases = [
            (
                "same-text-and-goals",
                &refinement,
                declined_draft,
                refused(),
            ),
            ("goals-changed", &refinement, under_older_goals, None),
            ("draft-rewritten", &refinement, of_older_text, None),
            (
                "new-card-other-case",
                &new_card,
                declined_new_card,
                refused(),
            ),
        ];

        for (case_name, item, decline, expected) in cases {
            assert_eq!(check_item(item, &[decline]), expected, "{case_name}");
        }
    }
}
