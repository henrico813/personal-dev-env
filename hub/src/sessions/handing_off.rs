//! Does the work of `hub handoff` and `hub adopt`. `hub handoff`
//! starts the next hub in OpenCode or in Pi through regent and checks
//! its effort. `hub adopt` takes over an older hub left open without a
//! handoff, or records a worker the hub did not launch. Read
//! `run_handoff` first. A hub once told the user the wrong effort
//! because nothing checked it.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use jiff::civil::Date;
use jiff::{Timestamp, Zoned};

use crate::decisions::rules::{self, LIVE_RULE_LIMIT};
use crate::external::herdr::Agent;
use crate::external::programs::{ProgramName, Role, SessionRef, StartRequest, opencode, pi};
use crate::layout::sidebar;
use crate::presence::away_file::{self, SavedTime, TimeForm, format_away_time};
use crate::sessions::session_review::write_review_handoff;
use crate::sessions::starting_values::{
    SessionPlace, make_handoff_prompt, make_session_title, read_handoff_topic, start_session,
};
use crate::sessions::{facts, hub_names};
use crate::shared::Outcome;
use crate::shared::events::{self, Event, EventKind};
use crate::shared::run_folder::{RunFolder, split_model_effort};
use crate::shared::{AgentName, HubError, Tools};
use crate::watch;

/// How long the next hub has to give its first reply.
const REPLY_TIME_LIMIT: Duration = Duration::from_secs(120);

/// The program `hub handoff` starts the next hub in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Harness {
    /// Runs the next hub in OpenCode, on the last --model '...' in a live
    /// rule of rules.md, one that hub rules counts
    #[value(name = "opencode")]
    OpenCode,
    /// Runs the next hub in Pi with the regent extension, on the last
    /// --regent-model '...' in a live rule of rules.md, one that hub
    /// rules counts
    Regent,
}

/// What `run_handoff` starts, from its command line.
pub struct HandoffRequest {
    pub name: AgentName,
    pub handoff: PathBuf,
    /// `None` starts the next hub in the program this hub runs in.
    pub harness: Option<Harness>,
    /// The folder the next hub opens in.
    pub cwd: PathBuf,
}

/// Starts the next hub in the program `--harness` picks, on the model
/// a live rule of `rules.md` names for that program, with `HUB_RUN` set.
/// Then it
/// records the handoff and reads back its first reply's effort. The
/// next hub's session title is its name and then the handoff's
/// heading, which `read_handoff_topic` reads.
/// Checks every input, and that the program can start the model,
/// before it starts anything. Right after the start it puts the hubs
/// at the top of the sidebar, and a failure there adds a warning line,
/// not an error. It appends the old hub's steps to the caller's
/// handoff file and writes a review handoff in the state folder before
/// the next hub gets its prompt, so the prompt reads the whole
/// handoff. While the user is away it also appends a
/// `## The user is away` section. A rerun appends the steps twice.
/// More than `LIVE_RULE_LIMIT` live rules add a warning line.
///
/// # Errors
///
/// `HubError::NotDone` for a missing input, before anything starts.
/// `HubError::Program` when the program refuses the model, which exits
/// 3, or cannot list its models, also before anything starts.
/// `HubError::NotDone` also for a failure after the start, worded
/// `started NAME, but ...` because the next hub already runs and a
/// rerun would start a second one.
pub fn run_handoff(
    tools: &Tools<'_>,
    run: &RunFolder,
    request: &HandoffRequest,
    now: &Zoned,
    poll: Duration,
) -> Result<Outcome, HubError> {
    let name = &request.name;
    let handoff = request.handoff.as_path();
    if !handoff.is_file() {
        return Err(HubError::NotDone(format!(
            "{} does not exist",
            handoff.display()
        )));
    }
    let Some(own_pane) = tools.own_pane else {
        return Err(HubError::NotDone(
            "run hub handoff in the hub's own pane".to_owned(),
        ));
    };
    let old = facts::read_named_hub_agent(tools, own_pane)?;
    let Some(old_session) = old.session_id.as_deref() else {
        return Err(HubError::NotDone(
            "Herdr does not know this hub's session".to_owned(),
        ));
    };
    let old_ran_pi = is_pi_session(&old, old_session);
    let default_harness = if old_ran_pi {
        Harness::Regent
    } else {
        Harness::OpenCode
    };
    let harness = request.harness.unwrap_or(default_harness);
    let title = make_session_title(name.as_str(), &read_handoff_topic(handoff));
    let (new_program, start) = choose_hub_program(tools, run, harness, now.date(), title)?;
    let model = &start.model;
    let handoff = std::path::absolute(handoff).map_err(|source| HubError::File {
        path: handoff.to_owned(),
        source,
    })?;

    let review = write_review_if_readable(
        tools.state_folder,
        run,
        &old,
        old_session,
        name.as_str(),
        now.date(),
    )?;
    let place = SessionPlace::Tab {
        workspace_id: old.workspace_id.clone(),
    };
    start_session(
        tools,
        new_program,
        &place,
        name.as_str(),
        &start,
        run,
        &request.cwd,
    )?;
    // Before any step that can fail, since a hub without its tag is
    // missing from the "go to" list. Herdr reports a slow first prompt
    // as a failure.
    let gather_warning = sidebar::gather_after_hub_start(tools);
    let started_but =
        |error: HubError| HubError::NotDone(format!("started {}, but {error}", name.as_str()));
    let handoff_event = Event {
        at: now.timestamp(),
        kind: EventKind::Handoff {
            old: old.name.clone(),
            tab: old.tab_id.clone(),
            new: name.as_str().to_owned(),
            old_session: Some(old_session.to_owned()),
            old_program: name_agent_program(&old),
            new_program: Some(new_program.to_saved_name()),
            review: review.clone(),
            run: None,
        },
    };
    events::append_event(run, &handoff_event).map_err(started_but)?;
    append_old_hub_steps(&handoff, &old, review.as_deref()).map_err(started_but)?;
    if let Some(since) = away_file::read_away(tools.state_folder).state.since {
        append_away_section(&handoff, &since, now).map_err(started_but)?;
    }
    tools
        .herdr
        .prompt(name.as_str(), &make_handoff_prompt(&handoff))
        .map_err(|error| started_but(error.into()))?;
    let effort = wait_for_reply_effort(tools, name, new_program, poll).map_err(started_but)?;

    let (_, expected) = split_model_effort(model);
    let expected = expected.unwrap_or("default");
    let Some(effort) = effort else {
        return Err(HubError::NotDone(format!(
            "started {}, but it gave no reply in {} seconds, so its effort is unchecked",
            name.as_str(),
            REPLY_TIME_LIMIT.as_secs()
        )));
    };
    if effort != expected {
        return Err(HubError::NotDone(format!(
            "started {}, but it runs at {effort} effort, not {expected}",
            name.as_str()
        )));
    }
    let in_harness = match harness {
        Harness::OpenCode => "",
        Harness::Regent => " in regent",
    };
    let mut lines = vec![
        format!(
            "started {}{in_harness} on {model}; its first reply ran at {effort}",
            name.as_str()
        ),
        describe_review(review.as_deref()),
    ];
    if let Some(warning) = gather_warning {
        lines.push(warning);
    }
    let live_count = rules::read_sorted_rules(run, tools, now.date())
        .map_err(started_but)?
        .live_count;
    if live_count > LIVE_RULE_LIMIT {
        lines.push(format!(
            "warning: {live_count} live rules, over {LIVE_RULE_LIMIT}; \
             run hub rules prune and ask the user which to end"
        ));
    }
    Ok(Outcome { lines })
}

/// Returns the program the next hub runs in for `harness`, and its
/// start under `title` on the model a live rule of `rules.md` names
/// for it, such as `claude-bridge/claude-sonnet-5-5#medium` for
/// regent. The program checks the model here, so a refusal comes
/// before anything starts.
///
/// # Errors
///
/// `HubError::NotDone` when `rules.md` has no live rule for `harness`,
/// or when the regent model names no thinking level.
/// `HubError::File` when `rules-approved.json` or
/// `rules-adopt-pending` cannot be read. `HubError::Program` when
/// the program refuses the model or cannot list its models.
fn choose_hub_program(
    tools: &Tools<'_>,
    run: &RunFolder,
    harness: Harness,
    today: Date,
    title: String,
) -> Result<(ProgramName, StartRequest), HubError> {
    let (program, model) = match harness {
        Harness::OpenCode => (
            opencode::PROGRAM,
            rules::read_rules_model(run, tools, today)?,
        ),
        Harness::Regent => {
            let model = rules::read_rules_regent_model(run, tools, today)?;
            // Pi always records a thinking level, so a model without one
            // would fail the effort check after the hub started.
            let (_, level) = split_model_effort(&model);
            if level.is_none() {
                return Err(HubError::NotDone(format!(
                    "--regent-model '{model}' in {} names no thinking level, such as #medium",
                    run.path().join("rules.md").display()
                )));
            }
            (pi::PROGRAM, model)
        }
    };
    tools.programs.get(program).check_model(&model)?;
    let start = StartRequest {
        role: Role::Hub,
        model,
        title,
    };
    Ok((program, start))
}

/// Makes this hub take over `name`, an older hub of the run that no
/// `run_handoff` named, or an auto hub whose run is over. Writes the
/// handoff for the old hub's session review. Records a `handoff` event,
/// so `run_clean` closes the old hub once it is idle, and `run_next`
/// with `start_reviews` set then starts any review. For an auto hub,
/// the event also names its run folder when exactly one folder names it
/// as hub, so `run_clean` can close that run's workspaces. Then puts
/// the hubs at the top of the sidebar, and a failure there adds a
/// warning line, not an error. When `name` is a worker, not a hub, it
/// only records the worker, so the watch watches it.
///
/// # Errors
///
/// `HubError::NotDone` outside the hub's own pane, when `hub adopt`
/// may not take over the hub `name`, when an auto hub has written no
/// end brief to this run folder, or when Herdr does not know the old
/// hub's session.
pub fn run_adopt(
    tools: &Tools<'_>,
    run: &RunFolder,
    name: &AgentName,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let Some(own_pane) = tools.own_pane else {
        return Err(HubError::NotDone(
            "run hub adopt in the hub's own pane".to_owned(),
        ));
    };
    let hub = facts::read_named_hub_agent(tools, own_pane)?;
    let old_hub = tools.herdr.get_agent(name.as_str())?;
    if !hub_names::is_hub_name(&old_hub.name) {
        return add_worker(run, &old_hub.name, now);
    }
    let memory = events::load_memory(run)?;
    let Some(old_session) = old_hub.session_id.as_deref() else {
        return Err(HubError::NotDone(format!(
            "Herdr does not know the session of {}",
            old_hub.name
        )));
    };
    if !hub_names::can_adopt_hub(
        &hub.name,
        &old_hub.name,
        old_session,
        &memory.handed_off_sessions,
    ) {
        return Err(HubError::NotDone(format!(
            "{} is not an auto hub or an older hub left without hub handoff",
            old_hub.name
        )));
    }
    // An auto hub between turns looks idle, so only its end brief, the
    // one report it writes here, shows that its run is over.
    if hub_names::is_auto_hub(&old_hub.name)
        && !run.list_reported_names()?.any.contains(&old_hub.name)
    {
        return Err(HubError::NotDone(format!(
            "{} has sent no end brief to this run folder yet",
            old_hub.name
        )));
    }

    // Only an auto run's workspaces hold nothing but its own sessions.
    // A kanban hub's run is never recorded, so clean leaves the user's
    // tabs alone.
    let auto_run = if hub_names::is_auto_hub(&old_hub.name) {
        watch::find_run_of_hub(tools.runs_folder, &old_hub.name)?
    } else {
        None
    };

    let review = write_review_if_readable(
        tools.state_folder,
        run,
        &old_hub,
        old_session,
        &hub.name,
        now.date(),
    )?;
    let adopted = Event {
        at: now.timestamp(),
        kind: EventKind::Handoff {
            old: old_hub.name.clone(),
            tab: old_hub.tab_id.clone(),
            new: hub.name.clone(),
            old_session: Some(old_session.to_owned()),
            old_program: name_agent_program(&old_hub),
            new_program: name_agent_program(&hub),
            review: review.clone(),
            run: auto_run,
        },
    };
    events::append_event(run, &adopted)?;
    let mut outcome = match review {
        Some(_) => Outcome::from_line(format!(
            "adopted {}; hub clean closes its tab once it is idle, then hub next --start-reviews starts {}",
            old_hub.name,
            hub_names::name_reviewer(&old_hub.name)
        )),
        None => Outcome {
            lines: vec![
                format!(
                    "adopted {}; hub clean closes its tab once it is idle",
                    old_hub.name
                ),
                describe_review(None),
            ],
        },
    };
    if let Some(warning) = sidebar::gather_after_hub_start(tools) {
        outcome.lines.push(warning);
    }
    Ok(outcome)
}

/// Tells whether `agent` runs `session` in Pi. Herdr reports a
/// starting pane's kind as unknown, so the ID's shape decides then.
/// It reads the program as the saved `handoff` event does, so the
/// handoff and a later watch agree.
fn is_pi_session(agent: &Agent, session: &str) -> bool {
    let saved_program = name_agent_program(agent);
    SessionRef::from_saved(session.to_owned(), saved_program.as_deref())
        .is_some_and(|session| session.program == pi::PROGRAM)
}

/// Returns the name a `handoff` event saves for the program Herdr
/// reports in `agent`'s pane, such as `opencode`, or `None` for a
/// program the hub does not read.
fn name_agent_program(agent: &Agent) -> Option<String> {
    ProgramName::from_kind(&agent.kind).map(ProgramName::to_saved_name)
}

/// Records NAME as a worker of the run, so the watch watches it. A
/// report NAME wrote before the adopt still counts, so a worker that
/// reported and waits on the hub gets no prod.
fn add_worker(run: &RunFolder, name: &str, now: &Zoned) -> Result<Outcome, HubError> {
    let reported = run.find_newest_report_time(name)?;
    let added = Event {
        at: now.timestamp(),
        kind: EventKind::WorkerAdded {
            name: name.to_owned(),
            after: None,
            owed_from: reported.and_then(|time| Timestamp::try_from(time).ok()),
            source: events::StartSource::Launch,
        },
    };
    events::append_event(run, &added)?;
    Ok(Outcome::from_line(format!(
        "adopted worker {name}; hub watch watches it now"
    )))
}

/// Writes the review handoff of the old hub and returns its path, or
/// returns `None` when hub cannot read the old hub's session, such as
/// a Claude Code session. A reviewer started then would have nothing
/// to read.
fn write_review_if_readable(
    state_folder: &Path,
    run: &RunFolder,
    old: &Agent,
    old_session: &str,
    new: &str,
    today: Date,
) -> Result<Option<PathBuf>, HubError> {
    let program = name_agent_program(old);
    let Some(session) = SessionRef::from_saved(old_session.to_owned(), program.as_deref()) else {
        return Ok(None);
    };
    write_review_handoff(state_folder, run, old, &session, new, today).map(Some)
}

/// Returns the line that names the review handoff, or says there is
/// none.
fn describe_review(review: Option<&Path>) -> String {
    match review {
        Some(path) => format!("review handoff {}", path.display()),
        None => "no session review: hub cannot read this hub's session".to_owned(),
    }
}

/// Adds to the next hub's handoff how the old hub's tab closes and how
/// its session review starts, or that it has none.
fn append_old_hub_steps(
    handoff: &Path,
    old: &Agent,
    review: Option<&Path>,
) -> Result<(), HubError> {
    let review_steps = match review {
        Some(review) => format!(
            "Session reviews are off unless the user asks for them. If the user
does, run `hub next --start-reviews`, which starts `{reviewer}` from
`{review}` once that tab has closed, and bring the review's pick list
to the user.",
            reviewer = hub_names::name_reviewer(&old.name),
            review = review.display(),
        ),
        None => "hub cannot read its session, so it gets no session review.".to_owned(),
    };
    let steps = format!(
        r#"
## The old hub

`{old}` handed off to you. Once it is idle or done, `hub next` lists
it as to-close; run `hub clean` to close its tab.
{review_steps}
"#,
        old = old.name,
    );
    OpenOptions::new()
        .append(true)
        .open(handoff)
        .and_then(|mut file| file.write_all(steps.as_bytes()))
        .map_err(|source| HubError::File {
            path: handoff.to_owned(),
            source,
        })
}

/// Adds the section `## The user is away` to the next hub's handoff.
/// The section always gives the date, since the file is read later.
fn append_away_section(handoff: &Path, since: &SavedTime, now: &Zoned) -> Result<(), HubError> {
    let section = format!(
        "\n## The user is away\n\nThe user is away since {}. Away ends only when the user \
         says they are back; run hub back then, and never before. Run hub status at the \
         start: its first line gives the state.\n",
        format_away_time(since, now, TimeForm::Dated)
    );
    OpenOptions::new()
        .append(true)
        .open(handoff)
        .and_then(|mut file| file.write_all(section.as_bytes()))
        .map_err(|source| HubError::File {
            path: handoff.to_owned(),
            source,
        })
}

/// Waits up to two minutes for the first reply of the session that
/// `program` runs, and returns its effort, or `None` when no reply came
/// in time. Herdr learns the session's ID only after the session
/// starts. So each `poll` asks Herdr for the ID and the program for the
/// reply again.
fn wait_for_reply_effort(
    tools: &Tools<'_>,
    name: &AgentName,
    program: ProgramName,
    poll: Duration,
) -> Result<Option<String>, HubError> {
    let deadline = Instant::now() + REPLY_TIME_LIMIT;
    let adapter = tools.programs.get(program);
    loop {
        let agent = tools.herdr.get_agent(name.as_str())?;
        if let Some(session) = &agent.session_id
            && let Some(effort) = adapter.read_first_reply_effort(session)?
        {
            return Ok(Some(effort));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(poll);
    }
}
