//! Does the work of `hub clean`, `hub park` and `hub stop`. They are the
//! only commands that close or park sessions. The tidy pass lives in
//! `sessions/tidy.rs`.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, Zoned};

use crate::auto::stall;
use crate::external::herdr::{Agent, AgentStatus};
use crate::sessions::hub_names::is_hub_name;
use crate::sessions::lifecycle::{Lifecycle, decide_lifecycle};
use crate::sessions::parking::{self, ParkOutcome};
use crate::sessions::tidy::{self, TAB_HOLDS_WORK, TidyAction, TidyOutcome, TidyScope};
use crate::sessions::{facts, tab_still_free};
use crate::shared::Outcome;
use crate::shared::run_folder::RunFolder;
use crate::shared::{AgentName, HubError, Tools, events};
use crate::watch;

/// Runs the tidy pass now on the sessions this run knows, as
/// `tidy::list_run_session_names` finds them. A tab with none of them
/// stays open, except in a finished auto run's workspace. A finished
/// `to-close` agent of another run closes with a tab it shares with
/// them. When an auto hub this run adopted is `to-close`, the tabs in
/// its workspace and in each workspace of a session its run started
/// may change too. A workspace that holds this hub's pane, another
/// open hub or the user's desk is left out. Prints one line per close,
/// park, forget or keep, then `nothing to close` when nothing changed. With
/// `dry_run`, it prints what it would do and changes nothing.
///
/// # Errors
///
/// A Herdr failure, or a run folder or state file it cannot read.
pub fn run_clean(
    tools: &Tools<'_>,
    run: &RunFolder,
    dry_run: bool,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    clean_sessions(tools, run, &[], None, dry_run, now)
}

/// Runs `run_clean` in each run whose hub this machine's Herdr lists, as
/// from that hub's pane, so each hub keeps its tab and workspace. When
/// two runs name one hub, only the newer is cleaned. An auto run is
/// left alone until its auto hub sends its end brief. A run that fails
/// leaves the others to go on.
///
/// # Errors
///
/// A Herdr failure, or a runs folder it cannot read. When a run failed,
/// `HubError::PartlyDone` with the other runs' lines.
pub fn run_clean_open_runs(
    tools: &Tools<'_>,
    dry_run: bool,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let mut skipped = Vec::new();
    let runs =
        watch::find_open_hub_runs(tools.runs_folder, &list_local_agents(tools)?, &mut skipped)?;
    // A run whose log cannot be read is skipped, not failed. The hub's
    // name is in that log, so whether that hub is open is unknown.
    let mut lines: Vec<String> = skipped.iter().map(|why| format!("skipped {why}")).collect();
    let mut failures = Vec::new();
    for (run, hub) in &runs {
        // An earlier run's clean can close this hub, as a kanban hub's
        // clean closes the auto hub it adopted.
        let is_open = list_local_agents(tools)?
            .iter()
            .any(|agent| agent.pane_id == hub.pane_id);
        if !is_open {
            continue;
        }
        match clean_open_run(tools, run, hub, dry_run, now) {
            Ok(run_lines) => lines.extend(run_lines),
            Err(error) => failures.push(format!("{}: {error}", run.path().display())),
        }
    }
    if runs.is_empty() {
        lines.push("no open hub".to_owned());
    }
    if failures.is_empty() {
        return Ok(Outcome { lines });
    }
    Err(HubError::PartlyDone {
        done: lines.join("\n"),
        error: Box::new(HubError::NotDone(failures.join("\n"))),
    })
}

/// Runs `run_clean` in RUN as from HUB's pane and returns the run
/// folder, then its lines, or one `skipped` line while RUN's auto run
/// is under way.
fn clean_open_run(
    tools: &Tools<'_>,
    run: &RunFolder,
    hub: &Agent,
    dry_run: bool,
    now: &Zoned,
) -> Result<Vec<String>, HubError> {
    let folder = run.path().display();
    if stall::is_auto_run_under_way(run)? {
        return Ok(vec![format!("skipped {folder}: auto run under way")]);
    }
    let hub_tools = Tools {
        own_pane: Some(hub.pane_id.as_str()),
        ..*tools
    };
    let outcome = run_clean(&hub_tools, run, dry_run, now)?;
    let mut lines = vec![format!("{folder}:")];
    lines.extend(outcome.lines.iter().map(|line| format!("  {line}")));
    Ok(lines)
}

/// Runs the tidy pass in each run whose hub is gone, on the sessions
/// `list_orphan_sessions` gives it, so a tab an ended run left open
/// closes by the same verdicts as in `run_clean`. A run that fails
/// leaves the others to go on, and an ended run that cannot be read or
/// whose auto run is under way prints a `skipped` line. Prints each
/// run's folder, then its lines, or `no ended run`.
///
/// # Errors
///
/// `HubError::File` before any tab closes when `session-waits.json`
/// cannot be read, since it may hold any session's wait.
/// `HubError::NotDone` with its `skipped` lines, before any tab
/// closes, when a run's log or a live run cannot be read, since that
/// run may name any session. Also a Herdr
/// or runs folder failure, and `HubError::PartlyDone` when a run failed.
pub fn run_clean_orphans(
    tools: &Tools<'_>,
    dry_run: bool,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    crate::decisions::waits::read_session_waits(tools.state_folder)?;
    let mut skipped = Vec::new();
    let mut unread = Vec::new();
    let agents = list_local_agents(tools)?;
    let ended_runs = list_orphan_sessions(tools, &agents, &mut skipped, &mut unread)?;
    if !unread.is_empty() {
        let mut lines: Vec<String> = unread.iter().map(|why| format!("skipped {why}")).collect();
        lines.push(
            "closed nothing, since a run that cannot be read may name any session".to_owned(),
        );
        return Err(HubError::NotDone(lines.join("\n")));
    }
    let mut lines: Vec<String> = skipped.iter().map(|why| format!("skipped {why}")).collect();
    let mut failures = Vec::new();
    for (run, names) in &ended_runs {
        match clean_ended_run(tools, run, names, dry_run, now) {
            Ok(run_lines) => lines.extend(run_lines),
            Err(error) => failures.push(format!("{}: {error}", run.path().display())),
        }
    }
    if ended_runs.is_empty() {
        lines.push("no ended run".to_owned());
    }
    if failures.is_empty() {
        return Ok(Outcome { lines });
    }
    Err(HubError::PartlyDone {
        done: lines.join("\n"),
        error: Box::new(HubError::NotDone(failures.join("\n"))),
    })
}

/// Cleans `names` in the ended run `run` and returns its folder line and
/// lines, or one `skipped` line while its auto run is under way.
fn clean_ended_run(
    tools: &Tools<'_>,
    run: &RunFolder,
    names: &BTreeSet<String>,
    dry_run: bool,
    now: &Zoned,
) -> Result<Vec<String>, HubError> {
    let folder = run.path().display();
    let auto_run_under_way = stall::is_auto_run_under_way(run)?;
    if auto_run_under_way {
        return Ok(vec![format!("skipped {folder}: auto run under way")]);
    }
    let names: Vec<String> = names.iter().cloned().collect();
    let outcome = clean_sessions(tools, run, &[], Some(&names), dry_run, now)?;
    let mut lines = vec![format!("{folder}:")];
    lines.extend(outcome.lines.iter().map(|line| format!("  {line}")));
    Ok(lines)
}

/// Returns each run whose hub is gone, with the names of the open
/// sessions that belong to it and to no run whose hub is open. A
/// session belongs to the ended run that added it last, or else to the
/// first that started it or holds its report. Hubs are left out, and
/// so is a run with no such session. The watcher counts these
/// sessions' tabs as a fault and `run_clean_orphans` cleans them, so
/// both judge the same sessions. A run whose log cannot be read, and
/// a live run whose sessions cannot be read, add `DIR: why` to
/// `unread`, since a session listed here may then be live. An ended
/// run whose sessions cannot be read adds it to `skipped` and claims
/// none.
///
/// # Errors
///
/// `HubError::File` when the runs folder cannot be read.
pub(crate) fn list_orphan_sessions(
    tools: &Tools<'_>,
    agents: &[Agent],
    skipped: &mut Vec<String>,
    unread: &mut Vec<String>,
) -> Result<Vec<(RunFolder, BTreeSet<String>)>, HubError> {
    let runs = watch::find_hub_runs(tools.runs_folder, agents)?;
    unread.extend(runs.failures);
    let mut live_names = BTreeSet::new();
    for run in &runs.live {
        live_names.extend(list_claimed_names(run, unread).into_keys());
    }
    // Each session's claim time and its run's place in `runs.gone`.
    let mut claims: BTreeMap<String, (Option<Timestamp>, usize)> = BTreeMap::new();
    for (index, run) in runs.gone.iter().enumerate() {
        for (name, added_at) in list_claimed_names(run, skipped) {
            let is_open = agents.iter().any(|agent| agent.name == name);
            let is_hub = is_hub_name(&name) || runs.hubs.contains(&name);
            let has_live_run = live_names.contains(&name);
            if !is_open || is_hub || has_live_run {
                continue;
            }
            let was_added_later = claims
                .get(&name)
                .is_none_or(|(claimed_at, _)| added_at > *claimed_at);
            if was_added_later {
                claims.insert(name, (added_at, index));
            }
        }
    }
    let mut ended_runs = Vec::new();
    for (index, run) in runs.gone.into_iter().enumerate() {
        let names: BTreeSet<String> = claims
            .iter()
            .filter(|(_, (_, owner))| *owner == index)
            .map(|(name, _)| name.clone())
            .collect();
        if !names.is_empty() {
            ended_runs.push((run, names));
        }
    }
    Ok(ended_runs)
}

/// Returns each session the run claims, with the time the run added
/// it as a worker, or `None` for one the run only started, holds a
/// report of or took over from an old hub. A run that cannot be read
/// adds `DIR: why` to `skipped` and claims none.
fn list_claimed_names(
    run: &RunFolder,
    skipped: &mut Vec<String>,
) -> BTreeMap<String, Option<Timestamp>> {
    let read = events::load_memory(run)
        .and_then(|memory| Ok((tidy::list_run_session_names(run, &memory)?, memory)));
    let (started, memory) = match read {
        Ok(read) => read,
        Err(error) => {
            skipped.push(format!("{}: {error}", run.path().display()));
            return BTreeMap::new();
        }
    };
    let mut names: BTreeMap<String, Option<Timestamp>> =
        started.into_iter().map(|name| (name, None)).collect();
    for (name, added) in &memory.workers {
        names.insert(name.clone(), Some(added.at));
    }
    names
}

/// Lists this machine's agents. Another machine's hubs keep their run
/// folders on that machine.
fn list_local_agents(tools: &Tools<'_>) -> Result<Vec<Agent>, HubError> {
    Ok(tools
        .herdr
        .list_agents()?
        .into_iter()
        .filter(|agent| agent.machine.is_none())
        .collect())
}

/// Runs the tidy pass as `run_clean` does, but on the sessions in
/// `names` instead of this run's, such as the ones the board's clean
/// dialog listed from every hub. A listed session the pass now keeps
/// stays open, with a `kept` line. An unlisted agent keeps its tab, so
/// the dialog's y key closes no session it did not name. A read or
/// handoff in `other_runs` counts as a finish, as in `run`.
///
/// # Errors
///
/// As `run_clean`.
pub fn run_clean_listed(
    tools: &Tools<'_>,
    run: &RunFolder,
    other_runs: &[RunFolder],
    names: &[String],
    now: &Zoned,
) -> Result<Outcome, HubError> {
    clean_sessions(tools, run, other_runs, Some(names), false, now)
}

/// Runs the tidy pass with this run's sessions and the workspaces of
/// each finished auto run it adopted as the scope, or with `only` as
/// the scope. With `only`, every other session is dropped first, so its
/// agent keeps its tab.
fn clean_sessions(
    tools: &Tools<'_>,
    run: &RunFolder,
    other_runs: &[RunFolder],
    only: Option<&[String]>,
    dry_run: bool,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let lock = tools.parked.take_tidy_lock()?;
    let mut memory = events::load_memory(run)?;
    for other_run in other_runs {
        memory.add_finish_times(events::load_memory(other_run)?);
    }
    let mut collected = facts::collect_session_facts(tools, run, &memory, now.timestamp())?;
    let (scope, kept_workspaces) = match only {
        Some(names) => {
            let names = names.iter().cloned().collect();
            let scope = TidyScope {
                names,
                retiring: Vec::new(),
            };
            (scope, Vec::new())
        }
        None => {
            let names = tidy::list_run_session_names(run, &memory)?;
            let (retiring, kept_workspaces) =
                tidy::find_retiring_workspaces(tools, &collected, &memory);
            (TidyScope { names, retiring }, kept_workspaces)
        }
    };
    // An agent with no facts keeps its tab. Plain clean keeps every
    // session, so another run's finished agent can close with a shared tab.
    if only.is_some() {
        collected
            .sessions
            .retain(|facts| scope.names.contains(&facts.name));
    }
    let mut outcomes = tidy::run_tidy_pass(tools, run, &collected, &scope, &lock, now, dry_run)?;
    outcomes.extend(kept_workspaces);
    let unlisted = if dry_run {
        Ok(())
    } else {
        unlist_left_sessions(run, &memory, &collected, now)
    };
    let mut lines: Vec<String> = outcomes
        .iter()
        .map(|outcome| outcome.format_line(dry_run))
        .collect();
    if !outcomes.iter().any(TidyOutcome::is_change) {
        lines.push("nothing to close".to_owned());
    }
    // The tabs already closed, so a failed log still prints their lines.
    if let Err(error) = unlisted {
        return Err(HubError::PartlyDone {
            done: lines.join("\n"),
            error: Box::new(error),
        });
    }
    Ok(Outcome { lines })
}

/// Logs `unlisted` for each session `hub next` listed as `to-close` or
/// `to-park` that left that state, so `hub next` names it again once it
/// returns. A session kept while the user is in its pane is such a one.
/// A session kept only because another pane holds its tab stays listed,
/// or `hub next` would name it again after every clean.
fn unlist_left_sessions(
    run: &RunFolder,
    memory: &events::Memory,
    collected: &facts::CollectedFacts,
    now: &Zoned,
) -> Result<(), HubError> {
    let names: Vec<String> = collected
        .sessions
        .iter()
        .filter(|facts| {
            memory
                .listed
                .get(&facts.name)
                .is_some_and(|listed| decide_lifecycle(facts).state.word() != listed.as_str())
        })
        .map(|facts| facts.name.clone())
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    let unlisted = events::Event {
        at: now.timestamp(),
        kind: events::EventKind::Unlisted { names },
    };
    events::append_event(run, &unlisted)
}

/// Parks one session now, by the same steps as the tidy pass, and
/// prints `parked NAME on KEY`. Its tab closes only when the tidy pass
/// would close it, so no other pane in the tab closes with it.
///
/// # Errors
///
/// `HubError::NotDone` when NAME is no session, or its state is not
/// `to-park`, with the reason, or its tab holds other work, or a card read
/// or request file failed. A Herdr, card or file failure otherwise.
pub fn run_park(
    tools: &Tools<'_>,
    run: &RunFolder,
    name: &AgentName,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let name = name.as_str();
    let _lock = tools.parked.take_tidy_lock()?;
    let memory = events::load_memory(run)?;
    let collected = facts::collect_session_facts(tools, run, &memory, now.timestamp())?;
    let Some(facts) = collected.sessions.iter().find(|facts| facts.name == name) else {
        return Err(HubError::NotDone(format!("no session {name}")));
    };
    let make_stays_error = |why: &str| HubError::NotDone(format!("{name} stays: {why}"));
    if let Some(problem) = tidy::find_unsafe_problem(&collected) {
        return Err(make_stays_error(problem));
    }
    let (panes, quiet_shells) = match &facts.agent {
        Some(agent) => tab_still_free::read_tab_panes(tools, &agent.tab_id)?,
        None => (Vec::new(), BTreeSet::new()),
    };
    let verdict = decide_lifecycle(facts);
    let is_park = verdict.state == Lifecycle::ToPark;
    let judged = [(facts, verdict)];
    let scope = BTreeSet::from([name.to_owned()]);
    let actions = tidy::plan_tidy_actions(
        &judged,
        &scope,
        &BTreeSet::new(),
        &panes,
        tools.own_pane,
        &quiet_shells,
    );
    if is_park && !matches!(actions.as_slice(), [TidyAction::Park { .. }]) {
        return Err(make_stays_error(TAB_HOLDS_WORK));
    }
    match parking::park_session(tools, run, facts, &panes, now)? {
        ParkOutcome::Parked(card) => Ok(Outcome::from_line(format!(
            "parked {name} on {}",
            card.as_str()
        ))),
        ParkOutcome::Stays(verdict) => Err(make_stays_error(verdict.pick_why_or_state())),
        ParkOutcome::TabInUse => Err(make_stays_error(TAB_HOLDS_WORK)),
    }
}

/// Closes one worker's tab now and prints
/// `stopped NAME, session saved on KEY`. The session is linked to its
/// card first, so the work can go on from the card. A worker with no
/// card still closes, with `stopped NAME, no card`.
///
/// # Errors
///
/// `HubError::NotDone` when NAME is no running session, is a hub, is
/// working and `force` is not set, has a card that cannot be read, or
/// shares its tab with other work.
/// A Herdr or card failure otherwise. A card failure leaves the tab
/// open.
pub fn run_stop(
    tools: &Tools<'_>,
    run: &RunFolder,
    name: &AgentName,
    force: bool,
) -> Result<Outcome, HubError> {
    let name = name.as_str();
    let _lock = tools.parked.take_tidy_lock()?;
    let memory = events::load_memory(run)?;
    let collected = facts::collect_session_facts(tools, run, &memory, Timestamp::now())?;
    let found = collected
        .sessions
        .iter()
        .find_map(|facts| match &facts.agent {
            Some(agent) if facts.name == name => Some((facts, agent)),
            _ => None,
        });
    let Some((facts, agent)) = found else {
        return Err(HubError::NotDone(format!("no live session {name}")));
    };
    let make_stays_error = |why: &str| HubError::NotDone(format!("{name} stays: {why}"));
    if is_hub_name(name) {
        return Err(make_stays_error("it is a hub"));
    }
    // The agent's own status, since a flagged worker can still be in
    // its turn.
    let is_working = matches!(agent.status, AgentStatus::Working | AgentStatus::Unknown);
    if is_working && !force {
        return Err(make_stays_error("working, add --force to stop it"));
    }
    if facts.card.is_none() && facts.card_unknown {
        return Err(make_stays_error("its card cannot be read"));
    }
    let (panes, quiet_shells) = tab_still_free::read_tab_panes(tools, &agent.tab_id)?;
    let holds_other_work = panes
        .iter()
        .any(|pane| pane.pane_id != agent.pane_id && !quiet_shells.contains(&pane.pane_id));
    if holds_other_work {
        return Err(make_stays_error(TAB_HOLDS_WORK));
    }
    let line = match &facts.card {
        Some(card) => {
            tools.cards.link_session(&card.key, name)?;
            format!("stopped {name}, session saved on {}", card.key.as_str())
        }
        None => format!("stopped {name}, no card"),
    };
    tools.herdr.close_tab(&agent.tab_id)?;
    Ok(Outcome::from_line(line))
}
