//! Gathers every session's facts from the external systems, calling
//! each as few times as it can. Read `collect_session_facts` first.
//! The small functions after it decide which slow calls a session
//! needs.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;

use super::events::Memory;
use super::lifecycle::{CardFacts, ReportFacts, SessionFacts};
use super::messages;
use super::parking::ParkedRecord;
use super::questions::LISTED_STAGES;
use super::run_folder::{ReportedNames, RunFolder};
use super::{HubError, Tools};
use crate::commands::sidebar;
use crate::external::cards::{CardError, CardKey, CardNote, ListedCard, Stage};
use crate::external::git::{self, Unsaved};
use crate::external::herdr::{Agent, AgentStatus};
use crate::external::programs::{ProgramError, ProgramName, SessionRef};
use crate::external::requests::{OpenRequests, RequestSource, SavedRequests};
use crate::watch::wait;

/// The facts of every session, and what the status view needs beside
/// them.
#[derive(Debug)]
pub(crate) struct CollectedFacts {
    pub sessions: Vec<SessionFacts>,
    /// The names with an unread report, a gone session's included.
    pub unread: Vec<String>,
    /// Cards in progress or needing the user's review, with no live
    /// or parked session.
    pub no_session: Vec<(CardKey, Stage)>,
    /// The names of parked records whose session is live again, left by
    /// a failed close or a reopen. The tidy pass deletes them.
    pub live_records: Vec<String>,
    /// Every card in the order `Cards::list_cards` gives, or none when
    /// that call failed.
    pub cards: Vec<ListedCard>,
    /// What `Cards::read_cards` gave for each open card a session, a
    /// parked record or a report names. A card that failed to read is
    /// left out.
    pub notes: BTreeMap<CardKey, CardNote>,
    /// One line per failed source, such as `cards: ...`.
    pub problems: Vec<String>,
}

/// The hub's own name, session and context, for the first status line
/// and the end of each news line.
#[derive(Debug, Default)]
pub(crate) struct HubLine {
    pub name: Option<String>,
    /// The hub's session, with the program Herdr reports for its pane,
    /// else the one its ID's shape gives. `None` when Herdr knows no
    /// session there, or neither gives a program.
    pub session: Option<SessionRef>,
    pub context_tokens: Option<u64>,
    /// The hub's pane ID when Herdr gives that pane no name.
    pub unnamed_pane: Option<String>,
}

impl HubLine {
    /// Returns the warning for a hub pane with no name, such as
    /// `hub pane has no name -> herdr agent rename w1:p3 NAME`.
    pub(crate) fn format_pane_warning(&self) -> Option<String> {
        self.unnamed_pane
            .as_deref()
            .map(format_unnamed_pane_warning)
    }
}

/// Returns the hub's own agent from its pane. A pane with no name is
/// `HubError::NotDone`, so a handoff never records an empty hub name.
pub(crate) fn read_named_hub_agent(tools: &Tools<'_>, own_pane: &str) -> Result<Agent, HubError> {
    let agent = tools.herdr.get_agent(own_pane)?;
    if agent.name.is_empty() {
        return Err(HubError::NotDone(format_unnamed_pane_warning(own_pane)));
    }
    Ok(agent)
}

/// Returns the agent that runs this command. That is the one whose
/// session is `session`, else the one in this pane. OpenCode's
/// background service can give its tool commands the `HERDR_PANE_ID`
/// of another pane, but sets `OPENCODE_SESSION_ID` for each tool call.
///
/// # Errors
///
/// `HubError::NotDone` outside Herdr, for a pane with no name, and when
/// the pane runs another session than `session`. Any Herdr error.
pub(crate) fn find_own_agent(
    tools: &Tools<'_>,
    session: Option<&SessionRef>,
) -> Result<Agent, HubError> {
    let session_id = session.map(|session| session.id.as_str());
    if let Some(session_id) = session_id {
        let agents = tools.herdr.list_agents()?;
        let own = agents
            .into_iter()
            .find(|agent| agent.session_id.as_deref() == Some(session_id));
        if let Some(agent) = own {
            return Ok(agent);
        }
    }
    let Some(own_pane) = tools.own_pane else {
        return Err(HubError::NotDone(
            "run this command in your own Herdr pane".to_owned(),
        ));
    };
    let agent = read_named_hub_agent(tools, own_pane)?;
    match (session_id, agent.session_id.as_deref()) {
        (Some(wanted), Some(found)) if wanted != found => {
            let other = match ProgramName::from_kind(&agent.kind) {
                Some(program) => format!("another {program} session"),
                None => "another session".to_owned(),
            };
            Err(HubError::NotDone(format!(
                "HERDR_PANE_ID names {}, which runs {other}",
                agent.name
            )))
        }
        _ => Ok(agent),
    }
}

fn format_unnamed_pane_warning(pane: &str) -> String {
    format!("hub pane has no name -> herdr agent rename {pane} NAME")
}

/// Gathers the facts of every live session but the hub's own, and of
/// every parked session that is not live again. A card, database,
/// report or request file failure becomes a problem line, not an
/// error. A request file that does not parse also keeps every live
/// session. A worker keeps its own card while `is_work_open` holds
/// for it and no newer live session took it over. Otherwise it takes
/// the first other card its newest report names that has not gone
/// past the user's review in `Stage` order, if any. Finish times count
/// back from `now`.
pub(crate) fn collect_session_facts(
    tools: &Tools<'_>,
    run: &RunFolder,
    memory: &Memory,
    now: Timestamp,
) -> Result<CollectedFacts, HubError> {
    let mut problems = Vec::new();
    let agents: Vec<Agent> = tools
        .herdr
        .list_agents()?
        .into_iter()
        .filter(|agent| Some(agent.pane_id.as_str()) != tools.own_pane)
        .collect();
    let live_names: BTreeSet<&str> = agents.iter().map(|agent| agent.name.as_str()).collect();
    let (live_records, parked): (Vec<ParkedRecord>, Vec<ParkedRecord>) = tools
        .parked
        .list_parked_records()?
        .into_iter()
        .partition(|record| live_names.contains(record.name.as_str()));
    let (cards, stages_failed) = match tools.cards.list_cards() {
        Ok(cards) => (cards, false),
        Err(error) => {
            add_card_problem(&mut problems, &error);
            (Vec::new(), true)
        }
    };
    let stages: BTreeMap<CardKey, Stage> = cards
        .iter()
        .map(|card| (card.key.clone(), card.stage))
        .collect();
    let board: BTreeSet<CardKey> = stages.keys().cloned().collect();
    let reported = run.list_reported_names()?;
    // A worker may move on to another card, as when it merges several
    // pull requests, so the cards its newest report names are its too.
    let mut report_keys = BTreeMap::new();
    for agent in &agents {
        if reported.any.contains(&agent.name) {
            let keys = read_reported_keys(run, &agent.name, &board, &mut problems);
            report_keys.insert(agent.name.clone(), keys);
        }
    }
    let named_keys = agents
        .iter()
        .filter_map(|agent| CardKey::find_card_in_name(&agent.name, &board))
        .chain(parked.iter().map(|record| record.card.clone()))
        .chain(report_keys.values().flatten().flatten().cloned());
    let open_keys: Vec<CardKey> = named_keys
        .filter(|key| {
            matches!(
                stages.get(key),
                Some(Stage::Draft | Stage::Todo | Stage::Active | Stage::InReview | Stage::Blocked)
            )
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut notes = BTreeMap::new();
    let mut failed_keys = BTreeSet::new();
    for (key, note) in open_keys.iter().zip(tools.cards.read_cards(&open_keys)) {
        match note {
            Ok(note) => {
                notes.insert(key.clone(), note);
            }
            Err(error) => {
                add_card_problem(&mut problems, &error);
                failed_keys.insert(key.clone());
            }
        }
    }
    let open_requests = read_open_requests(tools)?;
    // A file that does not parse may hold a session's waiting approval,
    // so every live session stays until the file is fixed.
    let has_bad_request = open_requests.bad_files > 0;
    if has_bad_request {
        problems.push(format!(
            "requests: {} files did not parse",
            open_requests.bad_files
        ));
    }
    let counts = messages::count_messages(run)?;
    let open_waits: BTreeSet<String> = wait::list_waits(run)?
        .into_iter()
        .map(|wait| wait.name)
        .collect();
    let live_ids: BTreeSet<String> = agents
        .iter()
        .filter_map(|agent| agent.session_id.clone())
        .collect();
    let workspaces = tools.herdr.list_workspaces()?;
    let desk_id = sidebar::find_desk(&workspaces).map(|desk| desk.workspace_id.as_str());

    let mut sessions = Vec::new();
    for agent in agents {
        let session_id = agent.session_id.as_deref();
        let read_card_facts = |key: &CardKey| {
            let note = notes.get(key);
            let stage = *stages.get(key)?;
            Some(CardFacts {
                key: key.clone(),
                stage,
                has_open_question: has_listed_question(note, stage),
                newer_session_live: note
                    .is_some_and(|note| has_newer_live_session(note, session_id, &live_ids)),
                from_report: false,
            })
        };
        let key = find_session_card(&agent.name, session_id, &board, &notes);
        let own_card = key.as_ref().and_then(read_card_facts);
        let reported_keys = report_keys.get(&agent.name);
        let reported_card = reported_keys
            .and_then(Option::as_ref)
            .into_iter()
            .flatten()
            .filter(|reported| Some(*reported) != key.as_ref())
            .filter_map(&read_card_facts)
            // A worker that reported a card needing the user's review
            // may still have merges to run for it.
            .find(|card| is_work_open(card.stage) || card.stage == Stage::InReview)
            .map(|card| CardFacts {
                from_report: true,
                ..card
            });
        // When a newer live session took over the session's own card, a
        // card the report names decides instead.
        let card = match own_card {
            Some(own) if is_work_open(own.stage) && !own.newer_session_live => Some(own),
            own => reported_card.or(own),
        };
        // A report that cannot be read, or a card it names whose note
        // failed to read, may hide work the worker still has.
        let report_unknown = match reported_keys {
            Some(Some(keys)) => keys.iter().any(|key| failed_keys.contains(key)),
            Some(None) => true,
            None => false,
        };
        let card_unknown = stages_failed
            || report_unknown
            || CardKey::find_card_in_name(&agent.name, &board)
                .is_some_and(|key| failed_keys.contains(&key));
        let reports = read_report_facts(&agent.name, &reported, memory);
        let report_read = reports.ever_reported && !reports.unread;
        let stage = card.as_ref().map(|card| card.stage);
        let unsaved = if should_check_git(&agent, stage, report_read) {
            check_card_worktrees(&agent, key.as_ref())
        } else {
            Unsaved::NotChecked
        };
        let program = tools.programs.find_for_kind(&agent.kind);
        let context_tokens = match (program, session_id, &agent.machine) {
            // Only this machine's session data can be read.
            (Some(program), Some(session), None) => match program.read_context_tokens(session) {
                Ok(tokens) => tokens,
                // A program that cannot read context yet shows none,
                // like a kind with no adapter.
                Err(ProgramError::NotSupported { .. }) => None,
                Err(error) => {
                    add_problem_once(&mut problems, format!("context: {error}"));
                    None
                }
            },
            _ => None,
        };
        sessions.push(SessionFacts {
            name: agent.name.clone(),
            approval_pending: has_bad_request
                || match_open_request(&agent, &open_requests.requests),
            filed_request_recently: match_open_request(&agent, &open_requests.recent),
            wait_open: open_waits.contains(&agent.name),
            handed_off: agent
                .session_id
                .as_deref()
                .is_some_and(|session| memory.handed_off_sessions.contains(session)),
            in_desk: desk_id == Some(agent.workspace_id.as_str()),
            finished_ago: find_finish_time(&agent, memory)
                .map(|finished| now.duration_since(finished)),
            messages: counts.get(&agent.name).copied().unwrap_or_default(),
            agent: Some(agent),
            parked: None,
            card,
            card_unknown,
            reports,
            unsaved,
            context_tokens,
        });
    }
    for record in parked {
        let card = stages.get(&record.card).map(|stage| CardFacts {
            key: record.card.clone(),
            stage: *stage,
            has_open_question: has_listed_question(notes.get(&record.card), *stage),
            newer_session_live: false,
            from_report: false,
        });
        sessions.push(SessionFacts {
            name: record.name.clone(),
            agent: None,
            card,
            card_unknown: false,
            reports: read_report_facts(&record.name, &reported, memory),
            messages: counts.get(&record.name).copied().unwrap_or_default(),
            unsaved: Unsaved::NotChecked,
            approval_pending: false,
            filed_request_recently: false,
            wait_open: false,
            handed_off: false,
            in_desk: false,
            finished_ago: None,
            context_tokens: None,
            parked: Some(record),
        });
    }

    let worked_on: BTreeSet<&CardKey> = sessions
        .iter()
        .filter_map(|facts| facts.card.as_ref().map(|card| &card.key))
        .collect();
    let no_session = stages
        .iter()
        .filter(|(key, stage)| {
            matches!(stage, Stage::Active | Stage::InReview) && !worked_on.contains(key)
        })
        .map(|(key, stage)| (key.clone(), *stage))
        .collect();
    Ok(CollectedFacts {
        sessions,
        unread: reported.unread.into_iter().collect(),
        no_session,
        live_records: live_records.into_iter().map(|record| record.name).collect(),
        cards,
        notes,
        problems,
    })
}

/// Reads the hub's own agent and its context by its pane ID, so a pane
/// with no name still gives its context. Anything that fails leaves a
/// field `None`, so a news line still prints.
pub(crate) fn read_hub_line(tools: &Tools<'_>) -> HubLine {
    let Some(pane) = tools.own_pane else {
        return HubLine::default();
    };
    let Ok(agent) = tools.herdr.get_agent(pane) else {
        return HubLine::default();
    };
    // Herdr reports a starting pane's kind as unknown, so the ID's shape
    // names the program until Herdr detects it.
    let session = agent.session_id.and_then(|id| {
        let program =
            ProgramName::from_kind(&agent.kind).or_else(|| ProgramName::from_id_shape(&id))?;
        Some(SessionRef { program, id })
    });
    let context_tokens = session.as_ref().and_then(|session| {
        let program = tools.programs.get(session.program);
        program.read_context_tokens(&session.id).ok().flatten()
    });
    let named = !agent.name.is_empty();
    HubLine {
        name: named.then_some(agent.name),
        session,
        context_tokens,
        unnamed_pane: (!named).then(|| pane.to_owned()),
    }
}

/// Returns the key in a session's name when `board` holds it, else the
/// key of a card read here whose `sessions` list holds its ID.
fn find_session_card(
    name: &str,
    session_id: Option<&str>,
    board: &BTreeSet<CardKey>,
    notes: &BTreeMap<CardKey, CardNote>,
) -> Option<CardKey> {
    if let Some(key) = CardKey::find_card_in_name(name, board) {
        return Some(key);
    }
    let session_id = session_id?;
    notes
        .iter()
        .find(|(_, note)| note.sessions.iter().any(|session| session == session_id))
        .map(|(key, _)| key.clone())
}

/// Returns the keys of cards on `board` that the session's newest
/// report names, or `None` when that report cannot be read.
fn read_reported_keys(
    run: &RunFolder,
    name: &str,
    board: &BTreeSet<CardKey>,
    problems: &mut Vec<String>,
) -> Option<Vec<CardKey>> {
    match run.read_newest_report(name) {
        Ok(text) => {
            Some(text.map_or_else(Vec::new, |text| CardKey::find_all_in_text(&text, board)))
        }
        Err(error) => {
            add_problem_once(problems, format!("reports: {error}"));
            None
        }
    }
}

/// Tells whether a card in this stage still has work to do.
fn is_work_open(stage: Stage) -> bool {
    matches!(stage, Stage::Draft | Stage::Todo | Stage::Active)
}

/// Reads the session's reports from the run folder and the hub's
/// memory. A message delivered after the last `run_read` counts as a
/// reply.
fn read_report_facts(name: &str, reported: &ReportedNames, memory: &Memory) -> ReportFacts {
    let last_read = memory.last_read.get(name);
    let last_delivered = memory.last_delivered.get(name);
    ReportFacts {
        unread: reported.unread.contains(name),
        ever_reported: reported.any.contains(name),
        replied_since_report: last_delivered.is_some() && last_delivered > last_read,
    }
}

/// Returns when the hub last read the agent's report or, for an old
/// hub, when a `handoff` event last named it, whichever is later.
fn find_finish_time(agent: &Agent, memory: &Memory) -> Option<Timestamp> {
    let read = memory.last_read.get(&agent.name);
    let handoff = agent
        .session_id
        .as_ref()
        .and_then(|session| memory.last_handoff.get(session));
    read.max(handoff).copied()
}

/// Tells whether a session could be parked or closed, so git must
/// look first. Only an idle or done session on this machine needs it,
/// and only when its card has reached the user's review or a later
/// stage in `Stage` order, or when it has no card and a read report.
fn should_check_git(agent: &Agent, stage: Option<Stage>, report_read: bool) -> bool {
    let is_free = matches!(agent.status, AgentStatus::Idle | AgentStatus::Done);
    let could_finish = match stage {
        Some(Stage::InReview | Stage::Blocked | Stage::Done | Stage::Dropped) => true,
        Some(Stage::Draft | Stage::Todo | Stage::Active) => false,
        None => report_read,
    };
    agent.machine.is_none() && is_free && could_finish
}

/// Returns the worst unsaved state across the session's linked
/// worktrees, turning a git failure into `Unsaved::GitFailed`.
fn check_card_worktrees(agent: &Agent, key: Option<&CardKey>) -> Unsaved {
    // git finds worktrees only from a folder, so with none nothing is
    // known to be safe.
    if agent.folders.is_empty() {
        return Unsaved::GitFailed("Herdr gave no folder".to_owned());
    }
    let worktrees = match git::find_card_worktrees(&agent.folders, key) {
        Ok(worktrees) => worktrees,
        Err(error) => return Unsaved::GitFailed(error.to_string()),
    };
    let mut worst = Unsaved::Clean;
    for worktree in worktrees {
        match git::check_unsaved(&worktree) {
            Ok(Unsaved::Files(path)) => worst = Unsaved::Files(path),
            Ok(Unsaved::Commits(path)) if worst == Unsaved::Clean => {
                worst = Unsaved::Commits(path);
            }
            Ok(_) => {}
            Err(error) => return Unsaved::GitFailed(error.to_string()),
        }
    }
    worst
}

/// Tells whether the card holds an open question that hub waiting
/// lists, which needs a card in one of `LISTED_STAGES`.
fn has_listed_question(note: Option<&CardNote>, stage: Stage) -> bool {
    LISTED_STAGES.contains(&stage) && note.is_some_and(|note| !note.open_questions.is_empty())
}

/// Tells whether this session has a later session on the card's list
/// that is still live. A session the card does not list never counts
/// as handed off.
fn has_newer_live_session(
    note: &CardNote,
    session_id: Option<&str>,
    live_ids: &BTreeSet<String>,
) -> bool {
    let Some(place) =
        session_id.and_then(|id| note.sessions.iter().position(|session| session == id))
    else {
        return false;
    };
    note.sessions[place + 1..]
        .iter()
        .any(|session| live_ids.contains(session))
}

/// Returns the open requests of both request folders as one list.
///
/// # Errors
///
/// `HubError::File` when a request folder cannot be read.
pub(crate) fn read_open_requests(tools: &Tools<'_>) -> Result<OpenRequests, HubError> {
    let mut merged = OpenRequests::default();
    for folder in tools.requests {
        let open = folder
            .list_open_requests()
            .map_err(|source| HubError::File {
                path: folder.folder().to_owned(),
                source,
            })?;
        merged.requests.extend(open.requests);
        merged.recent.extend(open.recent);
        merged.bad_files += open.bad_files;
    }
    Ok(merged)
}

/// Returns every request of both request folders as one list, judging
/// expiry at `now`.
///
/// # Errors
///
/// `HubError::File` when a request folder cannot be read.
pub(crate) fn read_saved_requests(
    tools: &Tools<'_>,
    now: Timestamp,
) -> Result<SavedRequests, HubError> {
    let mut merged = SavedRequests::default();
    for folder in tools.requests {
        let saved = folder
            .list_saved_requests(now)
            .map_err(|source| HubError::File {
                path: folder.folder().to_owned(),
                source,
            })?;
        merged.requests.extend(saved.requests);
        merged.bad_files += saved.bad_files;
    }
    Ok(merged)
}

/// Tells whether one of the requests came from the agent's pane or
/// session.
pub(crate) fn match_open_request(agent: &Agent, requests: &[RequestSource]) -> bool {
    requests
        .iter()
        .any(|request| is_request_from(agent, request))
}

/// Tells whether the request came from the agent's pane or session.
pub(crate) fn is_request_from(agent: &Agent, request: &RequestSource) -> bool {
    request.pane_id.as_deref() == Some(agent.pane_id.as_str())
        || (request.session_id.is_some() && request.session_id == agent.session_id)
}

/// Adds one `cards:` problem line, once however many card calls fail.
fn add_card_problem(problems: &mut Vec<String>, error: &CardError) {
    add_problem_once(problems, format!("cards: {error}"));
}

/// Adds a problem line unless one from the same source is there.
fn add_problem_once(problems: &mut Vec<String>, line: String) {
    let source = line.split(':').next().unwrap_or_default();
    if !problems
        .iter()
        .any(|known| known.split(':').next() == Some(source))
    {
        problems.push(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::test_values::make_agent;

    /// An open request keeps its session open, so the agent can read
    /// the result after the user approves. Matching the wrong session
    /// lets the tidy pass close the one that waits. A request and an
    /// agent that both lack a session ID must not match.
    #[test]
    fn match_open_request_needs_pane_or_session() {
        struct Case {
            name: &'static str,
            request: RequestSource,
            agent_session: Option<&'static str>,
            matched: bool,
        }
        let make_request = |pane_id: Option<&str>, session_id: Option<&str>| RequestSource {
            pane_id: pane_id.map(str::to_owned),
            session_id: session_id.map(str::to_owned),
        };
        let cases = [
            Case {
                name: "same-pane",
                request: make_request(Some("w1:demo-kb-007-impl"), None),
                agent_session: None,
                matched: true,
            },
            Case {
                name: "same-session",
                request: make_request(Some("w1:p9"), Some("ses_007")),
                agent_session: Some("ses_007"),
                matched: true,
            },
            Case {
                name: "other-session",
                request: make_request(None, Some("ses_009")),
                agent_session: Some("ses_007"),
                matched: false,
            },
            Case {
                name: "neither-has-session",
                request: make_request(Some("w1:p9"), None),
                agent_session: None,
                matched: false,
            },
        ];

        for case in cases {
            let agent = Agent {
                session_id: case.agent_session.map(str::to_owned),
                ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
            };

            let matched = match_open_request(&agent, &[case.request]);

            assert_eq!(matched, case.matched, "{}", case.name);
        }
    }

    /// After a handoff, the old session on a card closes and the newest
    /// stays. Reading the order backwards, or counting a session the
    /// card never listed, would close the session that does the work.
    #[test]
    fn has_newer_live_session_needs_later_id() {
        let note = CardNote {
            sessions: vec![
                "ses_plan".to_owned(),
                "ses_old".to_owned(),
                "ses_new".to_owned(),
            ],
            ..CardNote::default()
        };
        struct Case {
            name: &'static str,
            session_id: &'static str,
            live: &'static [&'static str],
            newer: bool,
        }
        let cases = [
            Case {
                name: "newer-live",
                session_id: "ses_old",
                live: &["ses_old", "ses_new"],
                newer: true,
            },
            Case {
                name: "only-older-live",
                session_id: "ses_new",
                live: &["ses_plan", "ses_new"],
                newer: false,
            },
            Case {
                name: "newer-gone",
                session_id: "ses_old",
                live: &["ses_old"],
                newer: false,
            },
            Case {
                name: "not-listed",
                session_id: "ses_other",
                live: &["ses_other", "ses_new"],
                newer: false,
            },
        ];

        for case in cases {
            let live_ids = case.live.iter().map(|id| (*id).to_owned()).collect();

            let newer = has_newer_live_session(&note, Some(case.session_id), &live_ids);

            assert_eq!(newer, case.newer, "{}", case.name);
        }
    }
}
