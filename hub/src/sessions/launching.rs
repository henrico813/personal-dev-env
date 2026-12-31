//! Starts a worker from its handoff file. It also does the
//! bookkeeping a hub once did by hand. A worker also runs it with
//! `--successor` to start its own next session. Read `run_launch`
//! first.

use std::path::PathBuf;

use jiff::Zoned;

use crate::external::cards::{CardKey, Stage};
use crate::external::herdr::Agent;
use crate::external::programs::{ProgramError, Role, SessionRef, StartRequest, agy, opencode};
use crate::layout::sidebar;
use crate::sessions::parking::find_card_workspace;
use crate::sessions::starting::ask_route_script;
use crate::sessions::starting_values::{
    SessionPlace, make_handoff_prompt, make_session_title, read_handoff_topic,
    start_program_in_place,
};
use crate::shared::Outcome;
use crate::shared::events::{self, Event, EventKind, StartSource};
use crate::shared::run_folder::RunFolder;
use crate::shared::{AgentName, HubError, Tools};
use crate::watch::handoff_asks;

/// What `run_launch` starts, from its command line.
pub struct LaunchRequest {
    /// A card key at its start, as in `demo-kb-007-impl`, makes the
    /// worker that card's worker.
    pub name: AgentName,
    pub handoff: PathBuf,
    pub mode: LaunchMode,
    /// The folder the worker opens in.
    pub cwd: PathBuf,
}

/// What `--harness` and `--model` ask the worker to run.
#[derive(Clone)]
pub enum WorkerStart {
    /// Runs OpenCode on a model that holds its effort, such as
    /// `github-copilot/claude-sonnet-5#high`.
    OpenCode { model: String },
    /// Runs Antigravity on a model such as `claude-opus-5-5-high`. When
    /// `model` is `None`, the routing script picks it for the job
    /// `kind`, such as `orchestrator`. It starts with no approval or
    /// folder trust prompt, as `agy::build_start` says, and gets its
    /// title through `/rename`. Its card gets no session link, since
    /// Herdr reports no session ID for an Antigravity pane.
    Agy { model: Option<String>, kind: String },
}

/// Who picks the new session's program, model and place.
pub enum LaunchMode {
    /// A hub starts a worker in `--workspace` or by the sidebar rule.
    Worker {
        start: WorkerStart,
        workspace: Option<String>,
    },
    /// A worker starts its own successor, in a new tab beside it on its
    /// own model and effort. The caller is `Tools::own_session`.
    Successor,
}

/// Starts the worker NAME and gives it its handoff. Its session title
/// is NAME and then its card's title, or without a card its handoff's
/// heading, as `make_session_title` says. A `worker_added` line in
/// the run's log makes the watch watch it, and a successor's line
/// makes the watch stop watching its caller. A worker with a card gets
/// a `Handoff PATH` note, and an OpenCode worker also links its
/// session on the card. Every start adds a line to `notes.md`. A card
/// ready to start moves into progress before the start, so the work
/// limit is checked first. An Antigravity worker differs as
/// `WorkerStart::Agy` says. A successor opens beside its caller, and the caller's "needs
/// you" mark goes once the successor has its handoff.
///
/// # Errors
///
/// `HubError::NotDone` before anything changes, for a missing handoff,
/// a running agent named NAME, no workspace to open in, or an
/// Antigravity worker whose `cwd` is not UTF-8. `HubError::File`, also
/// before anything changes, when the routing script finds no model
/// for an Antigravity worker. For a
/// successor, also when no agent runs the caller's session or the
/// session has no reply to take the model from. `HubError::Card` when
/// `Cards::move_to_active` refuses the move, also before the start. A
/// start that fails after the move is `HubError::PartlyDone` worded
/// `moved KEY to active, but ...`. After the start,
/// `HubError::PartlyDone` starts with `started NAME` and lists each
/// later step that finished, as in `started NAME, sent the handoff
/// prompt, but ...`, so the hub finishes the rest by hand instead of
/// running the command again.
pub fn run_launch(
    tools: &Tools<'_>,
    run: &RunFolder,
    request: &LaunchRequest,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    launch_with_source(tools, run, request, now, StartSource::Launch)
}

/// Does the work of `run_launch` and writes `source` into the
/// `worker_added` line, so the log tells a worker that `hub start`
/// started from one that `hub launch` started.
pub(crate) fn launch_with_source(
    tools: &Tools<'_>,
    run: &RunFolder,
    request: &LaunchRequest,
    now: &Zoned,
    source: StartSource,
) -> Result<Outcome, HubError> {
    let name = request.name.as_str();
    if !request.handoff.is_file() {
        return Err(HubError::NotDone(format!(
            "{} does not exist",
            request.handoff.display()
        )));
    }
    let handoff = std::path::absolute(&request.handoff).map_err(|source| HubError::File {
        path: request.handoff.clone(),
        source,
    })?;
    // A rerun after a failed step must not start a second worker.
    let agents = tools.herdr.list_agents()?;
    if agents.iter().any(|agent| agent.name == name) {
        return Err(HubError::NotDone(format!("{name} already runs")));
    }
    // A name such as `merge-553` has a key's shape, so only a card
    // that `card list` gives makes it a card session.
    let named_key = CardKey::find_in_name(name);
    let listed_card = match &named_key {
        Some(key) => {
            let list = tools.cards.list_cards_and_skipped()?;
            // Started as a session with no card, the worker would leave
            // its card unmoved, so a skipped card stops the launch.
            if let Some(note) = list.skipped.iter().find(|note| note.key == *key) {
                return Err(HubError::NotDone(format!(
                    "card skipped {}, which gave no answer; launch again later",
                    note.path
                )));
            }
            list.cards.into_iter().find(|card| card.key == *key)
        }
        None => None,
    };
    let topic = match &listed_card {
        Some(card) if !card.title.is_empty() => card.title.clone(),
        _ => read_handoff_topic(&handoff),
    };
    let card = listed_card.map(|card| (card.key, card.stage));
    let (place, worker_start, caller) = match &request.mode {
        LaunchMode::Worker { start, workspace } => {
            let card_key = card.as_ref().map(|(key, _)| key);
            let place = choose_place(tools, name, workspace.as_deref(), card_key)?;
            (place, start.clone(), None)
        }
        LaunchMode::Successor => {
            let (caller, model) = find_caller_and_model(tools, &agents, tools.own_session)?;
            let place = SessionPlace::Tab {
                workspace_id: caller.workspace_id.clone(),
            };
            (place, WorkerStart::OpenCode { model }, Some(caller))
        }
    };
    // The script probes each model, so it runs after the cheap checks.
    let worker_start = match worker_start {
        WorkerStart::Agy { model: None, kind } => WorkerStart::Agy {
            model: Some(ask_route_script(tools, &kind, "agy-cli")?),
            kind,
        },
        other => other,
    };
    let title = make_session_title(name, &topic);
    let program_start = match &worker_start {
        WorkerStart::OpenCode { model } => {
            let start_request = StartRequest {
                role: Role::Worker,
                model: model.clone(),
                title: title.clone(),
            };
            tools
                .programs
                .get(opencode::PROGRAM)
                .build_start(&start_request)?
        }
        WorkerStart::Agy { model, .. } => {
            // Antigravity matches trusted folders by their text, which a
            // lossy conversion would change.
            let Some(folder) = request.cwd.to_str() else {
                return Err(HubError::NotDone(format!(
                    "agy cannot trust {}, a folder whose path is not UTF-8",
                    request.cwd.display()
                )));
            };
            agy::build_start(model.as_deref(), folder)
        }
    };
    let is_agy = matches!(worker_start, WorkerStart::Agy { .. });
    let moved = match &card {
        Some((key, Stage::Todo)) => {
            tools.cards.move_to_active(key)?;
            Some(key)
        }
        _ => None,
    };

    let started = start_program_in_place(tools, program_start, &place, name, run, &request.cwd);
    let ids = match (started, moved) {
        (Ok(ids), _) => ids,
        (Err(error), Some(key)) => {
            return Err(HubError::PartlyDone {
                done: format!("moved {} to active", key.as_str()),
                error: Box::new(error),
            });
        }
        (Err(error), None) => return Err(error),
    };
    // The error lists each step that finished, so the hub redoes only
    // the rest by hand.
    let mut done = vec![format!("started {name}")];
    let make_partly_done_error = |done: &[String], error: HubError| HubError::PartlyDone {
        done: done.join(", "),
        error: Box::new(error),
    };
    let added = Event {
        at: now.timestamp(),
        kind: EventKind::WorkerAdded {
            name: name.to_owned(),
            after: caller.as_ref().map(|caller| caller.name.clone()),
            owed_from: None,
            source,
        },
    };
    events::append_event(run, &added).map_err(|error| make_partly_done_error(&done, error))?;
    done.push("recorded the worker".to_owned());
    // Antigravity has no title flag, so rename the empty session before
    // the handoff prompt. `/rename` starts no turn, so a waiting prompt
    // would time out. A missing title stops no work, so a failure only
    // warns.
    let rename_failure = if is_agy {
        tools
            .herdr
            .prompt_without_wait(name, &format!("/rename {title}"))
            .err()
    } else {
        None
    };
    tools
        .herdr
        .prompt(name, &make_handoff_prompt(&handoff))
        .map_err(|error| make_partly_done_error(&done, error.into()))?;
    done.push("sent the handoff prompt".to_owned());
    let pane = &ids.root_pane_id;
    let started_line = match &worker_start {
        WorkerStart::OpenCode { model } => format!("started {name} ({pane}) on {model}"),
        WorkerStart::Agy {
            model: Some(model), ..
        } => {
            format!("started {name} ({pane}) in agy on {model}")
        }
        WorkerStart::Agy { model: None, .. } => format!("started {name} ({pane}) in agy"),
    };
    let mut lines = vec![started_line];
    if let Some(error) = rename_failure {
        lines.push(format!(
            "the session has no title, since /rename failed: {error}"
        ));
    }
    if let SessionPlace::Workspace { label } = &place {
        lines.push(format!("new workspace {label}"));
    }
    if let (Some(key), None) = (&named_key, &card) {
        lines.push(format!(
            "card list shows no {}, so no card is linked",
            key.as_str()
        ));
    }
    if let Some((key, _)) = &card {
        let note = format!("Handoff {}", handoff.display());
        tools
            .cards
            .add_note(key, &note)
            .map_err(|error| make_partly_done_error(&done, error.into()))?;
        done.push("added the card note".to_owned());
        // `card link --session` reads the session ID from Herdr, which
        // reports none for an Antigravity pane.
        if !is_agy {
            tools
                .cards
                .link_session(key, name)
                .map_err(|error| make_partly_done_error(&done, error.into()))?;
            done.push("linked the session".to_owned());
        }
    }
    let note = format!(
        "started {name} ({}) from {}",
        ids.root_pane_id,
        handoff.display()
    );
    run.append_note_line(&note, now)
        .map_err(|error| make_partly_done_error(&done, error))?;
    done.push("wrote the notes line".to_owned());
    if let Some(caller) = &caller {
        // A marked session waits on the user, so `run_clean` would keep
        // the caller open after its successor took the work. This comes
        // last, so a failure here cannot skip the card link that
        // `run_clean` needs to close the caller.
        let away_pane =
            sidebar::find_away_pane(tools).map_err(|error| make_partly_done_error(&done, error))?;
        let away = away_pane.as_ref() == Some(&caller.pane_id);
        tools
            .herdr
            .clear_marks(&caller.pane_id, away)
            .map_err(|error| make_partly_done_error(&done, error.into()))?;
        done.push(format!("cleared the mark of {}", caller.name));
        if let Some(session) = &caller.session_id {
            handoff_asks::stop_asking(tools.state_folder, session)
                .map_err(|error| make_partly_done_error(&done, error))?;
            done.push(format!("stopped the handoff asks to {}", caller.name));
        }
    }
    Ok(Outcome { lines })
}

/// Returns where the worker opens, by the sidebar rule of the hub's
/// skill. `--workspace` names the workspace, made when
/// missing. Otherwise a card's worker opens in its card's workspace,
/// else in a new one named after the card. Work with no card opens in
/// the hub's own workspace.
fn choose_place(
    tools: &Tools<'_>,
    name: &str,
    workspace: Option<&str>,
    card: Option<&CardKey>,
) -> Result<SessionPlace, HubError> {
    if let Some(label) = workspace {
        let workspaces = tools.herdr.list_workspaces()?;
        let found = workspaces
            .into_iter()
            .find(|workspace| workspace.label.eq_ignore_ascii_case(label));
        return Ok(match found {
            Some(workspace) => SessionPlace::Tab {
                workspace_id: workspace.workspace_id,
            },
            None => SessionPlace::Workspace {
                label: label.to_owned(),
            },
        });
    }
    if let Some(card) = card {
        let workspaces = tools.herdr.list_workspaces()?;
        return Ok(match find_card_workspace(&workspaces, card) {
            Some(workspace) => SessionPlace::Tab {
                workspace_id: workspace.workspace_id.clone(),
            },
            None => SessionPlace::Workspace {
                label: name_card_workspace(name, card),
            },
        });
    }
    let Some(own_pane) = tools.own_pane else {
        return Err(HubError::NotDone(
            "run hub launch in the hub's own pane, or pass --workspace".to_owned(),
        ));
    };
    let hub = tools.herdr.get_agent(own_pane)?;
    Ok(SessionPlace::Tab {
        workspace_id: hub.workspace_id,
    })
}

/// Returns the agent that runs the caller's session, and the model and
/// effort of its newest reply, read by the session's program.
fn find_caller_and_model(
    tools: &Tools<'_>,
    agents: &[Agent],
    session: Option<&SessionRef>,
) -> Result<(Agent, String), HubError> {
    let Some(SessionRef { program, id }) = session else {
        return Err(HubError::NotDone(
            "run hub launch --successor from an OpenCode session".to_owned(),
        ));
    };
    // Successors always run OpenCode, so only an OpenCode caller's model
    // can start a successor.
    if *program != opencode::PROGRAM {
        return Err(ProgramError::NotSupported {
            program: *program,
            ability: "launch a successor from",
        }
        .into());
    }
    let Some(caller) = agents
        .iter()
        .find(|agent| agent.session_id.as_deref() == Some(id.as_str()))
    else {
        return Err(HubError::NotDone(format!(
            "no live agent runs {program} session {id}"
        )));
    };
    let Some(model) = tools.programs.get(opencode::PROGRAM).read_model(id)? else {
        return Err(HubError::NotDone(format!(
            "{program} session {id} has no reply to take its model from"
        )));
    };
    Ok((caller.clone(), model))
}

/// Returns the label of a card's new workspace, the key and the rest
/// of the name, such as `demo-kb-007 plan-2` for `demo-kb-007-plan-2`.
fn name_card_workspace(name: &str, card: &CardKey) -> String {
    let key = card.to_lowercase();
    let role = name
        .strip_prefix(key.as_str())
        .unwrap_or_default()
        .trim_start_matches('-');
    format!("{key} {role}").trim_end().to_owned()
}
