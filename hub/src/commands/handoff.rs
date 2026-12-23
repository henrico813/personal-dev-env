//! Runs `hub handoff`, which starts the next hub in OpenCode or in Pi
//! through regent and checks its effort. Also runs `hub adopt`, which
//! takes over an older hub left open without a handoff, or records a
//! worker the hub did not launch.
//! `start_due_review` starts the old hub's session review for
//! `run_next` with `start_reviews` set. Read
//! `run_handoff` first. A hub once told the user the wrong effort
//! because nothing checked it. `start_session` also starts the workers
//! of `run_launch`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use jiff::civil::Date;
use jiff::{Timestamp, Zoned};

use super::rules::{self, LIVE_RULE_LIMIT};
use super::{Outcome, sidebar};
use crate::external::herdr::{Agent, AgentStart, NewPlace, PlaceIds};
use crate::external::programs::{ProgramName, Role, SessionRef, StartRequest, opencode, pi};
use crate::shared::away::{self, SavedTime, TimeForm, format_away_time};
use crate::shared::events::{self, Event, EventKind, Memory};
use crate::shared::run_folder::RunFolder;
use crate::shared::{AgentName, HubError, Tools};
use crate::shared::{facts, lifecycle};
use crate::watch;

/// How long the next hub has to give its first reply.
const REPLY_TIME_LIMIT: Duration = Duration::from_secs(120);

/// The effort a session review runs at, whatever the hub's own effort.
const REVIEW_EFFORT: &str = "high";

/// The words after the agent name in a session's title end within
/// this many characters, unless the first word alone is longer. It
/// keeps most card titles whole.
const TOPIC_LIMIT: usize = 48;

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

/// What `start_due_review` did, for the line `run_next` prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReviewStart {
    Started {
        old: String,
        reviewer: String,
    },
    Failed {
        old: String,
        review: PathBuf,
        reason: String,
    },
}

/// Starts the next hub in the program `--harness` picks, on the model
/// a live rule of `rules.md` names for that program, with `HUB_RUN` set. Then it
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
    if let Some(since) = away::read_away(tools.state_folder).state.since {
        append_away_section(&handoff, &since, now).map_err(started_but)?;
    }
    tools
        .herdr
        .prompt(name.as_str(), &make_handoff_prompt(&handoff))
        .map_err(|error| started_but(error.into()))?;
    let effort = wait_for_reply_effort(tools, name, new_program, poll).map_err(started_but)?;

    let expected = model
        .split_once('#')
        .map(|(_, effort)| effort)
        .filter(|effort| !effort.is_empty())
        .unwrap_or("default");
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
/// start under `title` on the model `rules.md` names for it, such as
/// `claude-bridge/claude-sonnet-5-5#medium` for regent. The program
/// checks the model here, so a refusal comes before anything starts.
///
/// # Errors
///
/// `HubError::NotDone` when `rules.md` has no live rule for `harness`, or
/// when the regent model names no thinking level. `HubError::Program`
/// when the program refuses the model or cannot list its models.
/// `HubError::File` when `rules-approved.json` or `rules-adopt-pending`
/// cannot be read.
fn choose_hub_program(
    tools: &Tools<'_>,
    run: &RunFolder,
    harness: Harness,
    today: Date,
    title: String,
) -> Result<(ProgramName, StartRequest), HubError> {
    let rules = run.path().join("rules.md");
    let (program, model) = match harness {
        Harness::OpenCode => {
            let model = run
                .read_rules_model(tools, today)?
                .ok_or_else(|| make_missing_model_error(tools, run, today, "--model"))?;
            (opencode::PROGRAM, model)
        }
        Harness::Regent => {
            let model = run
                .read_rules_regent_model(tools, today)?
                .ok_or_else(|| make_missing_model_error(tools, run, today, "--regent-model"))?;
            // Pi always records a thinking level, so a model without one
            // would fail the effort check after the hub started.
            let has_level = model
                .split_once('#')
                .is_some_and(|(_, level)| !level.is_empty());
            if !has_level {
                return Err(HubError::NotDone(format!(
                    "--regent-model '{model}' in {} names no thinking level, such as #medium",
                    rules.display()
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
    if !lifecycle::is_hub_name(&old_hub.name) {
        return add_worker(run, &old_hub.name, now);
    }
    let memory = events::load_memory(run)?;
    let Some(old_session) = old_hub.session_id.as_deref() else {
        return Err(HubError::NotDone(format!(
            "Herdr does not know the session of {}",
            old_hub.name
        )));
    };
    if !lifecycle::can_adopt_hub(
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
    if lifecycle::is_auto_hub(&old_hub.name)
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
    let auto_run = if lifecycle::is_auto_hub(&old_hub.name) {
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
            name_reviewer(&old_hub.name)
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
        },
    };
    events::append_event(run, &added)?;
    Ok(Outcome::from_line(format!(
        "adopted worker {name}; hub watch watches it now"
    )))
}

/// Starts the session review of an old hub once its tab has closed,
/// and returns what happened. Returns `None` when no review is due,
/// outside Herdr, and when the review already runs, as when the hub
/// started it by hand. Only that last case is recorded here. `run_next`
/// records a start or a failure when it prints the line, so a lost
/// line means one more try. `agents` are the live agents `run_next`
/// listed.
///
/// # Errors
///
/// `HubError::File` when the event log cannot be written. A failed
/// start is `ReviewStart::Failed`, not an error.
pub(crate) fn start_due_review(
    tools: &Tools<'_>,
    run: &RunFolder,
    memory: &Memory,
    agents: &[Agent],
    cwd: &Path,
    now: &Zoned,
) -> Result<Option<ReviewStart>, HubError> {
    let Some(own_pane) = tools.own_pane else {
        return Ok(None);
    };
    let is_live = |name: &str| agents.iter().any(|agent| agent.name == name);
    // The review's handoff tells the reviewer the old hub's tab is
    // closed, so the review waits for that.
    let Some((old, review)) = memory.reviews_due.iter().find(|(old, _)| !is_live(old)) else {
        return Ok(None);
    };
    let reviewer = name_reviewer(old);
    if is_live(&reviewer) {
        let started = Event {
            at: now.timestamp(),
            kind: EventKind::ReviewStarted {
                old: old.clone(),
                reviewer,
            },
        };
        events::append_event(run, &started)?;
        return Ok(None);
    }
    let start = match start_review(tools, run, own_pane, &reviewer, review, cwd, now.date()) {
        Ok(()) => ReviewStart::Started {
            old: old.clone(),
            reviewer,
        },
        Err(error) => ReviewStart::Failed {
            old: old.clone(),
            review: review.clone(),
            reason: error.to_string(),
        },
    };
    Ok(Some(start))
}

/// Returns the error for a model flag, such as `--model`, when no live
/// rule names its model. When an unapproved line names one, the error
/// says to run `hub rules adopt`. When the rules cannot be read, it
/// returns that file error instead.
fn make_missing_model_error(
    tools: &Tools<'_>,
    run: &RunFolder,
    today: Date,
    flag: &str,
) -> HubError {
    let rules = run.path().join("rules.md");
    let sorted = match rules::read_sorted_rules(run, tools, today) {
        Ok(sorted) => sorted,
        Err(error) => return error,
    };
    let named = format!("{flag} '");
    if sorted.unapproved.iter().any(|line| line.contains(&named)) {
        return HubError::NotDone(format!(
            "{} has a {flag} '...' line the user has not approved; run hub rules adopt",
            rules.display()
        ));
    }
    HubError::NotDone(format!("{} has no live {flag} '...' rule", rules.display()))
}

/// Starts `reviewer` in a new tab of the hub's own workspace, on the
/// model of the live `--model` rule at `REVIEW_EFFORT`, and gives it the
/// `review` handoff.
fn start_review(
    tools: &Tools<'_>,
    run: &RunFolder,
    own_pane: &str,
    reviewer: &str,
    review: &Path,
    cwd: &Path,
    today: Date,
) -> Result<(), HubError> {
    let Some(model) = run.read_rules_model(tools, today)? else {
        return Err(make_missing_model_error(tools, run, today, "--model"));
    };
    let base = model
        .split_once('#')
        .map_or(model.as_str(), |(base, _)| base);
    let request = StartRequest {
        role: Role::Worker,
        model: format!("{base}#{REVIEW_EFFORT}"),
        title: make_session_title(reviewer, &read_handoff_topic(review)),
    };
    let hub = tools.herdr.get_agent(own_pane)?;
    let place = SessionPlace::Tab {
        workspace_id: hub.workspace_id,
    };
    start_session(
        tools,
        // Reviews start as workers, and workers always run OpenCode.
        opencode::PROGRAM,
        &place,
        reviewer,
        &request,
        run,
        cwd,
    )?;
    tools.herdr.prompt(reviewer, &make_handoff_prompt(review))?;
    Ok(())
}

/// Returns the first prompt of a session started from `handoff`.
pub(crate) fn make_handoff_prompt(handoff: &Path) -> String {
    format!(
        "Read the handoff at {} and follow it. Load each skill it names when it says.",
        handoff.display()
    )
}

/// Returns the title of the session `name` for its program's session
/// list, the name and then the start of `topic`, such as
/// `demo-kb-007-impl Retry failed uploads`. The name comes first, so a
/// search for it finds the session and a narrow list cuts off only the
/// topic. The topic ends at its last whole word within `TOPIC_LIMIT`
/// characters, and an empty topic gives the name alone. A control
/// character ends a word as a space does, since Herdr refuses to start
/// a program with one in an argument.
pub(crate) fn make_session_title(name: &str, topic: &str) -> String {
    let is_gap = |character: char| character.is_whitespace() || character.is_control();
    let mut short = String::new();
    for word in topic.split(is_gap).filter(|word| !word.is_empty()) {
        let is_first_word = short.is_empty();
        let fits = short.chars().count() + 1 + word.chars().count() <= TOPIC_LIMIT;
        if is_first_word {
            // Kept even over the limit, so a topic never loses its only word.
            short.push_str(word);
        } else if fits {
            short.push(' ');
            short.push_str(word);
        } else {
            break;
        }
    }
    let short = short.trim_end_matches([',', ';', ':']);
    if short.is_empty() {
        name.to_owned()
    } else {
        format!("{name} {short}")
    }
}

/// Returns the words of the first `# ` heading of `handoff` without a
/// leading `Handoff:`, such as `build it` for `# Handoff: build it`.
/// Returns an empty string when the file has no such heading. A file
/// that cannot be read gives an empty string too, since a missing
/// title must not stop a session from starting.
pub(crate) fn read_handoff_topic(handoff: &Path) -> String {
    let text = fs::read_to_string(handoff).unwrap_or_default();
    let heading = text
        .lines()
        .find_map(|line| line.strip_prefix("# "))
        .unwrap_or_default();
    let topic = heading.strip_prefix("Handoff:").unwrap_or(heading);
    topic.trim().to_owned()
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

/// Writes the handoff for the session review of the old hub and
/// returns its path. Replaces a file of the same name. The handoff
/// names the session's program too, since an ID's shape cannot always
/// tell it.
fn write_review_handoff(
    state_folder: &Path,
    run: &RunFolder,
    old: &Agent,
    session: &SessionRef,
    new: &str,
    today: Date,
) -> Result<PathBuf, HubError> {
    let handoffs = state_folder.join("handoffs");
    let reviews = state_folder.join("session-reviews");
    let day = today.strftime("%Y%m%d").to_string();
    let reviewer = name_reviewer(&old.name);
    let previous = match find_newest_review(&reviews) {
        Some(path) => format!(
            r#"
The newest earlier review is `{path}`. Read it so you do not repeat
its proposals, and say when `{old}` repeated a mistake it named.
"#,
            path = path.display(),
            old = old.name,
        ),
        None => String::new(),
    };
    let text = format!(
        r#"# Handoff: session review of the hub {old}

You are a new session, agent `{reviewer}`, started by the hub
`{new}`. Review the hub session `{old}`, which ran the hub in Herdr
workspace `{workspace}` and handed off to `{new}` on {date}. Its
session ID is `{session}`. Its tab is closed; do not look for it in
Herdr.

Load `session-review` now.

## The session to review

Follow `session-review` with `--session {session} --program {program}`.
The hub's run
folder `{run}` holds `notes.md` (a dated log) and `rules.md` (the
user's standing decisions).
{previous}
## Your work

Follow `session-review`: collect the session's numbers, give at most
three proposals, list lessons as a pick list, and say what local
models could do. Also judge the autonomous workflow in its own
section:

- what ran without the user
- what still needed the user, and whether it had to
- mistakes made without the user, and how the user would have caught
  them
- proposals that cut both the user's load and those mistakes

Save the review as `{review}`, have it checked by one fresh subagent
as the skill says, then report in the skill's output format.

## Coordination

- Read: the session through `session-review`'s script, the run
  folder, the handoffs folder `{handoffs}`, the session-reviews
  folder `{reviews}`, and skills (read only).
- Edit: only `{review}` and your report `{report}`.
- Never edit skills, lessons, memories, rules files, cards or the run
  folder; the user picks what to apply.
- Never read or repeat a card or session the hub's handoffs mark as
  private.
- Report only to the hub `{new}`: write your report (replace its old
  text), then end your turn. Put questions there too. Never prompt the
  hub. Never use an interactive question tool, since Herdr then
  rejects every message to you.
- When the hub says the work is done, close your own tab with
  `herdr tab close <tab>`, where `<tab>` is `.result.agent.tab_id`
  from `herdr agent get "$HERDR_PANE_ID"`.

## Rules

No emojis; never the words "canonical" or "contract". Never report
dollars. Never print secret values.
"#,
        old = old.name,
        new = new,
        workspace = old.workspace_id,
        date = today,
        session = session.id,
        program = session.program.to_saved_name(),
        run = run.path().display(),
        review = reviews.join(format!("{day}-{}.md", old.name)).display(),
        handoffs = handoffs.display(),
        reviews = reviews.display(),
        report = run.path().join(format!("report-{reviewer}.md")).display(),
    );
    let path = handoffs.join(format!("{day}-{}-review.md", old.name));
    fs::create_dir_all(&handoffs)
        .and_then(|()| fs::write(&path, text))
        .map_err(|source| HubError::File {
            path: path.clone(),
            source,
        })?;
    Ok(path)
}

/// Returns the most recently changed review in `reviews`, or `None`
/// when the folder holds none.
fn find_newest_review(reviews: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(reviews).ok()?;
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .max_by_key(|path| {
            fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH)
        })
}

/// Returns `review-<old>`, cut to the 32 characters Herdr allows.
fn name_reviewer(old: &str) -> String {
    format!("review-{old}").chars().take(32).collect()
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
            reviewer = name_reviewer(&old.name),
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

/// Where `start_session` opens a session.
pub(crate) enum SessionPlace {
    /// A new tab, named after the session, in the workspace with this
    /// ID.
    Tab { workspace_id: String },
    /// A new workspace with this label.
    Workspace { label: String },
}

/// Starts a session of `program` in a new tab or workspace, with
/// `HUB_RUN` set in the pane, so the session's `hub` commands need no
/// `--run`. Returns the IDs Herdr gave the new place.
///
/// # Errors
///
/// `HubError::Program` when the program cannot build this start, before
/// any tab opens. `HubError::Herdr` when Herdr fails, which can leave
/// an empty tab or workspace.
pub(crate) fn start_session(
    tools: &Tools<'_>,
    program: ProgramName,
    place: &SessionPlace,
    name: &str,
    request: &StartRequest,
    run: &RunFolder,
    cwd: &Path,
) -> Result<PlaceIds, HubError> {
    let program_start = tools.programs.get(program).build_start(request)?;
    let env = vec![("HUB_RUN".to_owned(), run.path().display().to_string())];
    let ids = match place {
        SessionPlace::Tab { workspace_id } => {
            let tab = NewPlace {
                label: name.to_owned(),
                cwd: cwd.to_owned(),
                env,
            };
            tools.herdr.create_tab(workspace_id, &tab)?
        }
        SessionPlace::Workspace { label } => {
            let workspace = NewPlace {
                label: label.clone(),
                cwd: cwd.to_owned(),
                env,
            };
            tools.herdr.create_workspace(&workspace)?
        }
    };
    let start = AgentStart {
        name: name.to_owned(),
        pane_id: ids.root_pane_id.clone(),
        kind: program_start.kind,
        args: program_start.args,
    };
    tools.herdr.start_agent(&start)?;
    Ok(ids)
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
