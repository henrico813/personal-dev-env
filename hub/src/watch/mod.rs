//! Does the work of `hub watch`. `hub watch` is one program per machine
//! that runs outside every chat and watches every run on this machine
//! whose log names a hub. Read `run_watch`, then `check_once`. The
//! watch does only what the hub never does. It prods a worker whose
//! wait ended, and an idle worker that owes its run a report, once per
//! owed report. It marks a blocked worker "needs you". A prod is a line
//! the watch has Herdr type into a worker's pane. A report that waits
//! 10 minutes with no `run_next` line goes back to the hub, as a line
//! its next `run_next` call prints, and to the user's phone only when
//! the hub is gone. It also asks each idle session past the handoff
//! point to hand off, with or without a hub. The watch never types into
//! a hub's pane, so the user's own chat gets nothing from it. The phone
//! also hears of each new failed or skipped `pde-installer update`, and
//! of each auto run that stalls. It puts back the hubs and the desk
//! that a Herdr restart dropped from the sidebar's "go to" list, on
//! this machine in every check and on saved machines every 5 minutes.
//! Once a minute it starts the jobs of the job file that are due, and
//! writes the faults it finds to `faults.json` for the board. A
//! thread of its own probes the network share the share file names,
//! and clears it when it hangs.
//!
//! Its parts live beside it. `events` keeps its own kinds of line in
//! the run's log, `wake_after_job` keeps workers' waits,
//! `handoff_asks` asks for handoffs, `news` finds what `hub next`
//! prints, `update` reads the update's result, `notices` tells the
//! phone of new waits while the user is away, `wakeups` hands each
//! run its failed checks, finished requests and freed slots in a
//! scan the watch starts each minute, `jobs` runs the job file's
//! jobs, `share` clears a hung share, and `background`, `process`
//! and `phone` start the watch, check a PID and alert the phone.
//! `auto::stall` finds a stalled auto run for the watch and for
//! `hub auto now`.
//! `faults` finds the faults that the board shows.

pub mod background;
mod events;
pub mod faults;
pub(crate) mod handoff_asks;
pub mod jobs;
pub mod news;
mod notices;
mod phone;
mod process;
pub mod share;
mod update;
pub mod wake_after_job;
pub mod wakeups;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use jiff::{SignedDuration, Timestamp, Zoned};

use crate::auto::{self, stall};
use crate::decisions::questions::read_open_questions;
use crate::decisions::waits::sync_marks_now;
use crate::external::herdr::{Agent, AgentStatus, HerdrCode, HerdrError};
use crate::external::programs::Program;
use crate::layout::sidebar;
use crate::messages::queue::{self, Delivery, MessageCounts, Target};
use crate::presence::away_file;
use crate::sessions::{facts, hub_names};
use crate::shared::Outcome;
use crate::shared::events::{self as hub_events, Event, EventKind, Memory};
use crate::shared::run_folder::{self, APPROVED_FILE, RecordedHub, ReportedNames, RunFolder};
use crate::shared::run_folder_search::{RUN_PREFIX, is_run_folder_in, list_run_folders};
use crate::shared::{HubError, Tools};
use events::{IDLE_PROD_WHY, WatchEvent, WatchMemory, append_watch_event, load_watch_memory};
use jobs::{JobFacts, JobPaths, JobsMemory};
use share::SharePaths;
use wake_after_job::WaitFile;

pub use phone::PhoneBackoff;
pub(crate) use phone::send_phone_notification;

/// How long a worker that owes a report sits idle before its prod, and
/// again after it before the hub hears of it. An ordinary pause between
/// tool calls is far shorter.
const IDLE_LIMIT: SignedDuration = SignedDuration::from_mins(10);

/// How long a report waits with no `run_next` line before it counts as
/// missed.
const MISSED_AFTER: Duration = Duration::from_secs(10 * 60);

/// The oldest missed report that still sends a phone notification. Old
/// run folders keep unread reports from hubs closed long ago.
const PHONE_ALERT_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// How often the watch puts back the sidebar rows of saved machines.
/// Each call to another machine's Herdr goes over SSH and takes seconds.
const REMOTE_RESTORE_EVERY: Duration = Duration::from_secs(5 * 60);

/// How often the watch starts the jobs that are due.
const JOBS_EVERY: Duration = Duration::from_secs(60);
/// How often the watch sets and clears the "needs you" marks, so a
/// mark with no wait behind it is gone within two minutes.
const MARKS_EVERY: Duration = Duration::from_secs(60);

/// How often the watch looks for new waits to tell the phone of.
const NOTICES_EVERY: Duration = Duration::from_secs(60);

/// How often the watch writes `faults.json`. The board reads a file
/// older than 3 minutes as a stopped watcher.
const FAULTS_EVERY: Duration = Duration::from_secs(60);

/// How often the phone hears again of a stall that lasts.
const STALL_ALERT_EVERY: SignedDuration = SignedDuration::from_mins(60);

/// The oldest approval whose auto run can still alert a stall. An
/// overnight auto run approved late in the evening still counts the
/// next morning, and old run folders stay quiet.
pub(crate) const STALL_ALERT_MAX_AGE: SignedDuration = SignedDuration::from_hours(24);

/// The watch's folder in the state folder, which holds its lock and its
/// log.
const WATCH_FOLDER: &str = "hub";
const LOCK_FILE: &str = "watch.lock";
const LOG_FILE: &str = "watch.log";
/// Gets the output of each `hub watch wake` the watch starts.
const WAKE_LOG_FILE: &str = "wake.log";

/// Starts each prod, so a worker tells it from a person's message.
pub(crate) const PROD_PREFIX: &str = "hub watch: ";

/// The prod for a worker that went idle without a report.
const IDLE_PROD: &str = "you have been idle 10 minutes without a report. \
    If a long job runs, register it with hub wait and end your turn. \
    If you are done or stuck, write your report with hub report. \
    Otherwise go on.";

/// How `hub watch run` checks, built by `main`.
pub struct WatchOptions {
    /// The wait between checks, from `HUB_POLL_SECONDS`.
    pub poll: Duration,
    /// `None` checks until the process is stopped. Tests give a count.
    pub checks: Option<usize>,
    /// The folder that holds the run folders, `~/.local/state`.
    pub runs_folder: PathBuf,
    /// The program that sends a phone notification, `moshi-hook`.
    pub notifier: PathBuf,
    /// This program, which runs each due job as `hub watch job NAME`.
    pub program: PathBuf,
    /// The job file and the folder where each job's runs are kept.
    pub jobs: JobPaths,
    /// Where the share check reads its file and writes the clear
    /// command's output.
    pub share: SharePaths,
}

/// How `hub watch start` names its hub and starts the watch, built by
/// `main`.
pub struct WatchStart {
    /// This program, which runs in the background as `hub watch run`.
    pub program: PathBuf,
    /// The folder that holds the run folders, `~/.local/state`.
    pub runs_folder: PathBuf,
}

/// When the watch first saw each idle worker in its present Herdr
/// state, and the context it read then. Herdr raises an agent's
/// `state_seq` each time its status changes. The clock lives only in
/// the watch's process, so a restarted watch starts each clock again
/// and prods up to 10 minutes later.
#[derive(Default)]
pub struct IdleClock {
    since: BTreeMap<String, (u64, Timestamp)>,
    context: BTreeMap<String, (u64, Option<u64>)>,
    /// Since when no worker has worked, or `None` while one works or
    /// before the first check. A job's `idle_for` counts from it.
    no_work_since: Option<Timestamp>,
}

impl IdleClock {
    /// Returns how long no worker has worked at `now`, or `None` while
    /// one works or before the first check.
    pub fn count_time_without_work(&self, now: Timestamp) -> Option<SignedDuration> {
        self.no_work_since.map(|since| now.duration_since(since))
    }

    /// Starts the clock of each agent that became idle or done, and
    /// forgets each agent that works, is blocked or is gone.
    fn update(&mut self, agents: &[Agent], now: Timestamp) {
        let idle = agents.iter().filter(|agent| is_idle(agent)).map(|agent| {
            let since = match self.since.get(&agent.name) {
                Some((state_seq, since)) if *state_seq == agent.state_seq => *since,
                _ => now,
            };
            (agent.name.clone(), (agent.state_seq, since))
        });
        self.since = idle.collect();
        let since = &self.since;
        self.context.retain(|name, (state_seq, _)| {
            since.get(name).is_some_and(|(seq, _)| seq == state_seq)
        });
    }

    /// Returns the agent's context, read from its program once in each idle
    /// state. The read scans the whole session, too slow for every check of
    /// every session.
    fn read_idle_context(
        &mut self,
        program: &dyn Program,
        agent: &Agent,
        session: &str,
    ) -> Result<Option<u64>, HubError> {
        if let Some((state_seq, tokens)) = self.context.get(&agent.name)
            && *state_seq == agent.state_seq
        {
            return Ok(*tokens);
        }
        let tokens = program.read_context_tokens(session)?;
        self.context
            .insert(agent.name.clone(), (agent.state_seq, tokens));
        Ok(tokens)
    }

    /// Starts the count of time without work when no worker works, and
    /// ends it when one does. The caller leaves hubs out, since a hub
    /// that waits in `hub next` shows as working.
    fn record_worker_activity(&mut self, is_any_working: bool, now: Timestamp) {
        self.no_work_since = if is_any_working {
            None
        } else {
            self.no_work_since.or(Some(now))
        };
    }

    /// Tells whether the agent has sat in its present idle state for
    /// `IDLE_LIMIT` by `now`.
    fn is_idle_past_limit(&self, agent: &Agent, now: Timestamp) -> bool {
        self.since
            .get(&agent.name)
            .is_some_and(|(state_seq, since)| {
                *state_seq == agent.state_seq && now.duration_since(*since) >= IDLE_LIMIT
            })
    }
}

/// The runs `find_hub_runs` found.
pub(crate) struct HubRuns {
    /// Runs whose hub Herdr lists now.
    pub live: Vec<RunFolder>,
    /// Runs whose hub Herdr no longer lists, such as a hub that ended or
    /// handed off to a hub in a new run folder.
    pub gone: Vec<RunFolder>,
    /// The hub name of every run whose log was read, live or gone. A hub
    /// that `hub watch start` named need not end in `-hub-N`.
    pub hubs: BTreeSet<String>,
    /// A line for each run folder whose log cannot be read.
    pub failures: Vec<String>,
}

/// A run whose log names its hub.
struct WatchedRun {
    run: RunFolder,
    /// The hub's memory, for announced reports, delivered messages, added
    /// workers and unanswered prods.
    memory: Memory,
    /// What the watch itself did in this run.
    watch: WatchMemory,
    /// The hub as Herdr lists it, or `None` when it is gone.
    hub: Option<Agent>,
}

/// What one check read from a run about its workers.
struct RunWorkers {
    reported: ReportedNames,
    /// Messages the hub holds in `sends/` until each worker can take
    /// them.
    held: BTreeMap<String, MessageCounts>,
    /// The names whose wait in this run stays open.
    open_waits: BTreeSet<String>,
}

/// Takes the watch lock, then runs `check_once` and passes on the last
/// update's result every `poll`. Each check also sets this machine's
/// sidebar rows again, and fills in those of saved machines in the
/// first check and every `REMOTE_RESTORE_EVERY` after. It sets and
/// clears the "needs you" marks from the wait list in the first check
/// and every `MARKS_EVERY` after. It removes old job runs once at
/// start, and starts the due jobs in the first check and every
/// `JOBS_EVERY` after, each only while its guards hold. It starts
/// the share check on a thread of its own and logs its lines. It
/// starts `hub watch wake` as a child each minute, once the last one
/// ended. A second watch, such as one systemd started while
/// `restart_stopped_watch` started another, waits here and takes over
/// if the first ends. Each failure goes to `log` once while it
/// lasts, and the next check runs, so a Herdr or file failure never
/// ends the watch.
///
/// # Errors
///
/// `HubError::File` when the lock file cannot be made or locked.
pub fn run_watch(
    tools: &Tools<'_>,
    options: &WatchOptions,
    log: &mut dyn Write,
) -> Result<Outcome, HubError> {
    let folder = tools.state_folder.join(WATCH_FOLDER);
    fs::create_dir_all(&folder).map_err(|source| HubError::File {
        path: folder.clone(),
        source,
    })?;
    let _lock = run_folder::take_file_lock(&folder.join(LOCK_FILE))?;
    let mut clock = IdleClock::default();
    let mut backoff = PhoneBackoff::default();
    let mut last_failures = Vec::new();
    let mut last_remote_restore: Option<Instant> = None;
    // Kept until the next try, so a machine that stays off is logged
    // once.
    let mut remote_failures = Vec::new();
    if let Err(error) = jobs::prune_old_runs(&options.jobs.folder, Timestamp::now()) {
        let _ = writeln!(log, "hub watch: {error}");
    }
    let mut last_marks_sync: Option<Instant> = None;
    // Kept until the next sync, so a failure that lasts is logged once.
    let mut marks_failure: Option<String> = None;
    let mut last_notice_check: Option<Instant> = None;
    let mut notice_failure: Option<String> = None;
    let mut last_fault_pass: Option<Instant> = None;
    let mut fault_failures = Vec::new();
    let mut last_jobs_check: Option<Instant> = None;
    let mut job_failures = Vec::new();
    let mut jobs_memory = JobsMemory::default();
    let share_lines =
        share::watch_share_in_background(options.share.clone(), options.notifier.clone());
    let mut wake_scan = None;
    let mut checks = 0;
    while options.checks.is_none_or(|limit| checks < limit) {
        let now = Zoned::now();
        let mut failures = match check_once(tools, options, &mut clock, &mut backoff, &now) {
            Ok(failures) => failures,
            Err(error) => {
                // A check that failed read no worker, so it cannot say
                // that none works.
                clock.no_work_since = None;
                vec![error.to_string()]
            }
        };
        if let Err(error) = sidebar::sync_go_to_list(tools) {
            failures.push(format!("could not restore the sidebar: {error}"));
        }
        if last_remote_restore.is_none_or(|restored| restored.elapsed() >= REMOTE_RESTORE_EVERY) {
            remote_failures = sidebar::restore_other_machines(tools);
            last_remote_restore = Some(Instant::now());
        }
        failures.extend(remote_failures.iter().cloned());
        if last_marks_sync.is_none_or(|synced| synced.elapsed() >= MARKS_EVERY) {
            marks_failure = sync_marks_now(tools, now.timestamp())
                .err()
                .map(|error| format!("marks not synced: {error}"));
            last_marks_sync = Some(Instant::now());
        }
        failures.extend(marks_failure.iter().cloned());
        if last_jobs_check.is_none_or(|checked| checked.elapsed() >= JOBS_EVERY) {
            // Read the time again, since the check and the sidebar
            // restore may have taken seconds since `now`.
            let jobs_now = Zoned::now();
            let no_work_for = clock.count_time_without_work(jobs_now.timestamp());
            let away = away_file::read_away(tools.state_folder).state;
            let facts = JobFacts {
                local_time: jobs_now.time(),
                no_work_for,
                user_away: away.since.is_some(),
            };
            job_failures = jobs::start_due_jobs(
                &options.jobs,
                &options.program,
                &options.notifier,
                jobs_now.timestamp(),
                &facts,
                &mut jobs_memory,
            );
            last_jobs_check = Some(Instant::now());
        }
        failures.extend(job_failures.iter().cloned());
        failures.extend(share::take_share_lines(&share_lines));
        // The scan reads the whole board, which can take over a
        // minute, so it runs as a child and no check waits for it.
        let wake_log = folder.join(WAKE_LOG_FILE);
        failures.extend(wakeups::start_scan_when_idle(
            &options.program,
            &wake_log,
            &mut wake_scan,
            Instant::now(),
        ));
        // The update's notice needs no Herdr, so it goes out while Herdr
        // is down too.
        if let Err(error) = update::pass_on_update_result(
            tools.state_folder,
            &folder,
            &options.notifier,
            &mut backoff,
            now.timestamp(),
        ) {
            failures.push(error.to_string());
        }
        if last_notice_check.is_none_or(|checked| checked.elapsed() >= NOTICES_EVERY) {
            notice_failure = notices::notify_new_waits(
                tools,
                &options.runs_folder,
                &options.notifier,
                &mut backoff,
                &now,
            )
            .err()
            .map(|error| format!("wait notice not sent: {error}"));
            last_notice_check = Some(Instant::now());
        }
        failures.extend(notice_failure.iter().cloned());
        if last_fault_pass.is_none_or(|passed| passed.elapsed() >= FAULTS_EVERY) {
            fault_failures = faults::save_found_faults(tools, &options.runs_folder, &now)
                .unwrap_or_else(|error| vec![format!("faults not saved: {error}")]);
            last_fault_pass = Some(Instant::now());
        }
        failures.extend(fault_failures.iter().cloned());
        // A lasting failure, such as Herdr being down, would otherwise
        // fill the log every few seconds.
        for failure in failures
            .iter()
            .filter(|failure| !last_failures.contains(*failure))
        {
            // A failed write to the log must not end the watch.
            let _ = writeln!(log, "hub watch: {failure}");
        }
        last_failures = failures;
        checks += 1;
        thread::sleep(options.poll);
    }
    Ok(Outcome { lines: Vec::new() })
}

/// Runs one check of every run whose log names a hub, at `now`. It
/// lists Herdr's agents once and reads each run, passing on missed
/// reports. In each run whose hub runs, it prods workers whose wait
/// ended. Then it checks each worker in the run that claims it, the
/// last run whose `hub start`, `hub launch` or `hub adopt` added it.
/// It marks a claimed blocked worker "needs you" and prods a claimed
/// idle one that owes a report, but only while the claiming run's hub
/// runs. A wait open in any run keeps a worker from that prod. Last, it
/// asks idle sessions past the handoff point to hand off, whether or
/// not a run claims them, but only when every run log was read.
/// Returns each failure, most of them led by their run folder, so one
/// broken run never stops the others.
///
/// # Errors
///
/// A failure to list Herdr's agents or the run folders, which ends this
/// check.
pub fn check_once(
    tools: &Tools<'_>,
    options: &WatchOptions,
    clock: &mut IdleClock,
    backoff: &mut PhoneBackoff,
    now: &Zoned,
) -> Result<Vec<String>, HubError> {
    // The watch cannot read another machine's files, so it leaves that
    // machine's sessions to its own watch.
    let agents: Vec<Agent> = tools
        .herdr
        .list_agents()?
        .into_iter()
        .filter(|agent| agent.machine.is_none())
        .collect();
    clock.update(&agents, now.timestamp());
    let mut failures = Vec::new();
    let runs = find_watched_runs(&options.runs_folder, &agents, &mut failures)?;
    // A run that could not be read may claim any agent.
    let mut every_run_read = failures.is_empty();
    // Each run's log keeps its own last prod of a worker, and a prod in
    // any run counts. Keeping one state number per worker would let an
    // older prod in one run hide a newer prod in another.
    let mut prodded: BTreeSet<(String, u64)> = runs
        .iter()
        .flat_map(|watched| watched.watch.prodded.clone())
        .collect();
    let mut read_runs = Vec::new();
    for watched in &runs {
        if let Err(error) = pass_on_missed_reports(options, watched, backoff, now) {
            failures.push(describe_run_failure(&watched.run, &error));
        }
        if let Err(error) = alert_if_run_stalled(tools, options, watched, &agents, now) {
            failures.push(describe_run_failure(&watched.run, &error));
        }
        // A run whose hub is gone prods nobody, but its claims and open
        // waits still count.
        let read = if watched.hub.is_some() {
            prod_waits_and_read_run(tools, watched, &agents, &mut prodded, now, &mut failures)
        } else {
            read_run_claims(watched)
        };
        match read {
            Ok(workers) => read_runs.push((watched, workers)),
            Err(error) => {
                failures.push(describe_run_failure(&watched.run, &error));
                every_run_read = false;
            }
        }
    }
    let open_waits: BTreeSet<&str> = read_runs
        .iter()
        .flat_map(|(_, workers)| workers.open_waits.iter().map(String::as_str))
        .collect();
    // A hub that `hub watch start` named need not end in `-hub-N`.
    let hubs: BTreeSet<&str> = runs
        .iter()
        .filter_map(|watched| watched.watch.hub.as_deref())
        .collect();
    let is_any_worker_working = agents.iter().any(|agent| {
        let has_hub_name = hub_names::is_hub_name(&agent.name);
        let is_named_hub = hubs.contains(agent.name.as_str());
        let is_working = agent.status == AgentStatus::Working;
        !has_hub_name && !is_named_hub && is_working
    });
    clock.record_worker_activity(is_any_worker_working, now.timestamp());
    for agent in agents
        .iter()
        .filter(|agent| !hub_names::is_hub_name(&agent.name) && !hubs.contains(agent.name.as_str()))
    {
        // A worker belongs to the run that added it last. Each run keeps
        // its own prods, so two runs could each prod it once per report.
        let claim = read_runs
            .iter()
            .filter_map(|(watched, workers)| {
                let added = watched.memory.workers.get(&agent.name)?;
                Some((added.at, watched, workers))
            })
            .max_by_key(|(added_at, _, _)| *added_at);
        let Some((_, watched, workers)) = claim else {
            continue;
        };
        if agent.status == AgentStatus::Blocked && !agent.marked {
            // This loop leaves out every hub, so no row here shows the
            // word `away`.
            let marked = tools
                .herdr
                .mark_needs_you(&agent.pane_id, &[AgentStatus::Blocked], false);
            if let Err(error) = marked {
                failures.push(HubError::from(error).to_string());
            }
        }
        if !clock.is_idle_past_limit(agent, now.timestamp())
            || open_waits.contains(agent.name.as_str())
        {
            continue;
        }
        // A run whose hub is gone prods nobody, and no other run takes
        // over its workers.
        if watched.hub.is_none() {
            continue;
        }
        if let Err(error) = prod_idle_worker(tools, watched, workers, agent, &mut prodded, now) {
            failures.push(describe_run_failure(&watched.run, &error));
        }
    }
    // A run that could not be read may name a hub with no `-hub-N`
    // name, and the ask must never go to a hub's pane.
    if every_run_read {
        let held: Vec<_> = read_runs.iter().map(|(_, workers)| &workers.held).collect();
        let asked = handoff_asks::ask_for_handoffs(
            tools,
            &agents,
            &hubs,
            &held,
            clock,
            &prodded,
            &mut failures,
        );
        if let Err(error) = asked {
            failures.push(error.to_string());
        }
    }
    Ok(failures)
}

/// Prods each worker whose wait in the run ended, and returns what the
/// run says about its workers. A wait that fails adds to `failures`.
fn prod_waits_and_read_run(
    tools: &Tools<'_>,
    watched: &WatchedRun,
    agents: &[Agent],
    prodded: &mut BTreeSet<(String, u64)>,
    now: &Zoned,
    failures: &mut Vec<String>,
) -> Result<RunWorkers, HubError> {
    let held = queue::count_messages(&watched.run)?;
    let open_waits = prod_ended_waits(tools, &watched.run, agents, &held, prodded, now, failures)?;
    let reported = watched.run.list_reported_names()?;
    Ok(RunWorkers {
        reported,
        held,
        open_waits,
    })
}

/// Returns what a run whose hub is gone says about its workers, with
/// every wait counted as open, and prods nobody.
fn read_run_claims(watched: &WatchedRun) -> Result<RunWorkers, HubError> {
    let open_waits = wake_after_job::list_waits(&watched.run)?
        .into_iter()
        .map(|wait| wait.name)
        .collect();
    Ok(RunWorkers {
        reported: watched.run.list_reported_names()?,
        held: queue::count_messages(&watched.run)?,
        open_waits,
    })
}

/// Prods a worker the caller found idle long enough, once for each
/// report it owes the run. The prod is recorded in the run's event log
/// after Herdr took it. A worker already prodded for the report it owes
/// gets no second prod, and the hub may hear of it instead, as
/// `record_unanswered_prod` says. Nothing happens while the worker has
/// an unread report, owes none, or was prodded in this Herdr state.
fn prod_idle_worker(
    tools: &Tools<'_>,
    watched: &WatchedRun,
    workers: &RunWorkers,
    agent: &Agent,
    prodded: &mut BTreeSet<(String, u64)>,
    now: &Zoned,
) -> Result<(), HubError> {
    if workers.reported.unread.contains(&agent.name) {
        return Ok(());
    }
    let Some(owed_since) = find_owed_since(&watched.run, &watched.memory, &agent.name)? else {
        return Ok(());
    };
    // An idle prod sent after the report became due asked for it.
    let last_prod = watched.watch.idle_prods.get(&agent.name).copied();
    if let Some(prodded_at) = last_prod.filter(|prodded_at| *prodded_at >= owed_since) {
        return record_unanswered_prod(watched, agent, owed_since, prodded_at, now);
    }
    if prodded.contains(&(agent.name.clone(), agent.state_seq)) {
        return Ok(());
    }
    let held_count = count_held(&workers.held, &agent.name);
    if prod_worker(tools, agent, held_count, IDLE_PROD)? {
        record_prod(&watched.run, agent, IDLE_PROD_WHY, now)?;
        prodded.insert((agent.name.clone(), agent.state_seq));
    }
    Ok(())
}

/// Records a `prod_unanswered` event, which the next `run_next` call
/// prints, once the worker's prod at `prodded_at` is 10 minutes old,
/// and never twice for the report due since `owed_since`. The caller
/// has already checked that the worker sat idle `IDLE_LIMIT` and
/// still owes that report.
fn record_unanswered_prod(
    watched: &WatchedRun,
    agent: &Agent,
    owed_since: Timestamp,
    prodded_at: Timestamp,
    now: &Zoned,
) -> Result<(), HubError> {
    let has_waited = now.timestamp().duration_since(prodded_at) >= IDLE_LIMIT;
    let was_recorded = watched.memory.unanswered.get(&agent.name) == Some(&owed_since);
    if !has_waited || was_recorded {
        return Ok(());
    }
    let unanswered = Event {
        at: now.timestamp(),
        kind: EventKind::ProdUnanswered {
            name: agent.name.clone(),
            since: owed_since,
        },
    };
    hub_events::append_event(&watched.run, &unanswered)
}

/// Leads a failure with the run folder it came from, for the log.
fn describe_run_failure(run: &RunFolder, error: &HubError) -> String {
    format!("{}: {error}", run.path().display())
}

/// Removes each wait that ended, then prods its worker. Returns
/// the names whose wait stays open, including a wait whose prod has to
/// wait, as while the user is in the worker's pane. Such a wait ends
/// again at the next check. A wait that fails adds to `failures` and
/// stays open, and the run's other waits are still checked.
fn prod_ended_waits(
    tools: &Tools<'_>,
    run: &RunFolder,
    agents: &[Agent],
    held: &BTreeMap<String, MessageCounts>,
    prodded: &mut BTreeSet<(String, u64)>,
    now: &Zoned,
    failures: &mut Vec<String>,
) -> Result<BTreeSet<String>, HubError> {
    let mut open = BTreeSet::new();
    for wait in wake_after_job::list_waits(run)? {
        match prod_if_wait_ended(tools, run, agents, held, prodded, &wait, now) {
            Ok(false) => {}
            Ok(true) => {
                open.insert(wait.name);
            }
            Err(error) => {
                failures.push(describe_run_failure(run, &error));
                open.insert(wait.name);
            }
        }
    }
    Ok(open)
}

/// Removes the worker's wait when it ended, then prods the worker.
/// Returns whether the wait counts as open in this check.
fn prod_if_wait_ended(
    tools: &Tools<'_>,
    run: &RunFolder,
    agents: &[Agent],
    held: &BTreeMap<String, MessageCounts>,
    prodded: &mut BTreeSet<(String, u64)>,
    wait: &WaitFile,
    now: &Zoned,
) -> Result<bool, HubError> {
    let Some(why) = wait.find_end(now) else {
        return Ok(true);
    };
    let Some(agent) = agents.iter().find(|agent| agent.name == wait.name) else {
        // Herdr can leave a worker out of its list for a moment, as
        // after a restart, so its wait stays until its deadline.
        if now.timestamp() >= wait.deadline {
            wake_after_job::remove_wait_if_unchanged(run, wait)?;
        }
        return Ok(false);
    };
    let held_count = count_held(held, &agent.name);
    if !can_prod_now(agent, held_count) {
        return Ok(true);
    }
    // Removing first means a removal that keeps failing cannot prod the
    // worker at every check. The worker may have written a newer wait
    // since the list.
    wake_after_job::remove_wait_if_unchanged(run, wait)?;
    let text = format!("your wait ended, since {why}. Check the job and go on.");
    if prod_worker(tools, agent, held_count, &text)? {
        record_prod(run, agent, &format!("wait ended, {why}"), now)?;
        prodded.insert((agent.name.clone(), agent.state_seq));
    }
    Ok(false)
}

/// Returns how many messages the hub holds for NAME.
fn count_held(held: &BTreeMap<String, MessageCounts>, name: &str) -> usize {
    held.get(name).map_or(0, |counts| counts.held)
}

/// Returns when the report NAME owes the run became due, or `None` when
/// it owes none. A report becomes due when `hub start`, `hub launch`
/// or `hub adopt` adds the worker, and again when a message reaches
/// it. A report written since then pays it, as does one an adopted
/// worker wrote before the adopt. A name the run never added owes
/// none.
fn find_owed_since(
    run: &RunFolder,
    memory: &Memory,
    name: &str,
) -> Result<Option<Timestamp>, HubError> {
    let Some(added) = memory.workers.get(name) else {
        return Ok(None);
    };
    let owed_since = match memory.last_delivered.get(name) {
        Some(delivered) => (*delivered).max(added.owed_from),
        None => added.owed_from,
    };
    let reported = run.find_newest_report_time(name)?;
    let is_paid = reported.is_some_and(|reported| reported >= SystemTime::from(owed_since));
    Ok((!is_paid).then_some(owed_since))
}

/// Tells whether a held message would go to the worker now. It would
/// not while the user is in the worker's pane, or while the hub holds
/// a message for it.
fn can_prod_now(agent: &Agent, held_count: usize) -> bool {
    queue::choose_delivery(&Target::Live(agent.clone()), held_count) == Delivery::Now
}

/// Has Herdr type the prod into the worker's pane, only when a held
/// message would go now. So it never types while the user is in the
/// worker's pane, and never ahead of a message the hub holds for it.
/// Returns false when the prod waits for a later check.
fn prod_worker(
    tools: &Tools<'_>,
    agent: &Agent,
    held_count: usize,
    text: &str,
) -> Result<bool, HubError> {
    if !can_prod_now(agent, held_count) {
        return Ok(false);
    }
    match tools
        .herdr
        .prompt(&agent.name, &format!("{PROD_PREFIX}{text}"))
    {
        Ok(()) => Ok(true),
        // Herdr reports a stall or a timeout only after the text went
        // in. A stall can leave it pasted, and one Enter sends it.
        Err(error) if error.may_have_arrived() => {
            if let HerdrError::Refused {
                code: HerdrCode::AgentPromptStalled,
                ..
            } = error
            {
                queue::submit_pasted_text(tools.herdr, &agent.name);
            }
            Ok(true)
        }
        Err(error) => Err(error.into()),
    }
}

/// Records a prod of the worker in its present Herdr state.
fn record_prod(run: &RunFolder, agent: &Agent, why: &str, now: &Zoned) -> Result<(), HubError> {
    let prodded = WatchEvent::WorkerProdded {
        name: agent.name.clone(),
        state_seq: agent.state_seq,
        why: why.to_owned(),
    };
    append_watch_event(run, prodded, now)
}

/// Passes on each report that waited 10 minutes with no `run_next`
/// line, once per report version. While the run's hub runs, a
/// `report_missed` event makes its next `run_next` call print
/// `missed report NAME`, and nothing types into the hub's pane. When
/// the hub is gone from Herdr, one phone notification tells the user
/// instead, for reports from the last day only. It is recorded only
/// once sent, so a refused or held-back one is tried again once
/// `backoff` allows.
///
/// # Errors
///
/// A file failure, or the notifier's failure, which leaves the
/// notification unrecorded.
fn pass_on_missed_reports(
    options: &WatchOptions,
    watched: &WatchedRun,
    backoff: &mut PhoneBackoff,
    now: &Zoned,
) -> Result<(), HubError> {
    let (memory, watch) = (&watched.memory, &watched.watch);
    let late: Vec<_> = watched
        .run
        .list_reports(now)?
        .into_iter()
        .filter(|report| report.age >= MISSED_AFTER)
        .filter(|report| memory.announced.get(&report.name) != Some(&report.mtime_ns))
        .collect();
    if watched.hub.is_some() {
        for report in late
            .iter()
            .filter(|report| memory.missed.get(&report.name) != Some(&report.mtime_ns))
        {
            let missed = Event {
                at: now.timestamp(),
                kind: EventKind::ReportMissed {
                    name: report.name.clone(),
                    mtime_ns: report.mtime_ns,
                },
            };
            hub_events::append_event(&watched.run, &missed)?;
        }
        return Ok(());
    }
    let new: Vec<_> = late
        .iter()
        .filter(|report| report.age <= PHONE_ALERT_MAX_AGE)
        .filter(|report| watch.alerted.get(&report.name) != Some(&report.mtime_ns))
        .collect();
    if new.is_empty() {
        return Ok(());
    }
    let hub = watch.hub.as_deref().unwrap_or("the hub");
    let names: Vec<&str> = new.iter().map(|report| report.name.as_str()).collect();
    let title = format!("{hub} is gone");
    let message = format!(
        "Report {} waits in {} with no hub running.",
        names.join(", "),
        watched.run.path().display()
    );
    let sent = backoff
        .send(&options.notifier, &title, &message, now.timestamp())
        .map_err(HubError::NotDone)?;
    if !sent {
        return Ok(());
    }
    for report in &new {
        let alerted = WatchEvent::PhoneAlerted {
            name: report.name.clone(),
            mtime_ns: report.mtime_ns,
        };
        append_watch_event(&watched.run, alerted, now)?;
    }
    Ok(())
}

/// Tells the phone when an auto run approved in the last 24 hours has
/// stalled for 15 minutes, as `stall` says, with or without its hub, and again each
/// hour while the stall lasts. The cards are read only when an alert
/// may be due. An alert is recorded only once sent, so a refused one
/// is tried again at the next check.
///
/// # Errors
///
/// A `card` or file failure, or the notifier's failure.
fn alert_if_run_stalled(
    tools: &Tools<'_>,
    options: &WatchOptions,
    watched: &WatchedRun,
    agents: &[Agent],
    now: &Zoned,
) -> Result<(), HubError> {
    let Some(approved_text) = watched.run.read_file_if_exists(APPROVED_FILE)? else {
        return Ok(());
    };
    let Some(approved) = stall::read_approval_time(&approved_text, now) else {
        return Ok(());
    };
    if now.timestamp().duration_since(approved.timestamp()) > STALL_ALERT_MAX_AGE {
        return Ok(());
    }
    let list = auto::read_run_list(&approved_text);
    let Some(quiet) = stall::find_quiet_run(
        &watched.run,
        list.number,
        list.run_keys(),
        approved.timestamp(),
        agents,
        &watched.memory,
        now,
    )?
    else {
        return Ok(());
    };
    let watch = &watched.watch;
    let alerted_lately = watch.stall_alerted.is_some_and(|(since, at)| {
        since == quiet.since && now.timestamp().duration_since(at) < STALL_ALERT_EVERY
    });
    if watch.ended_since == Some(quiet.since) || alerted_lately {
        return Ok(());
    }
    let mut questions = read_open_questions(tools.cards)?;
    questions.retain(|question| list.run_keys().contains(&question.key));
    let stages = tools.cards.list_cards()?;
    let stall = match stall::judge_quiet_run(&quiet, &stages, &questions) {
        stall::Verdict::Ended(_) => {
            let ended = WatchEvent::RunEnded { since: quiet.since };
            return append_watch_event(&watched.run, ended, now);
        }
        stall::Verdict::Stalled(stall) => stall,
    };
    let title = match list.number {
        Some(number) => format!("Auto run {number} stalled"),
        None => "An auto run stalled".to_owned(),
    };
    let message = format!("Stalled {}", stall.describe(now));
    phone::send_phone_notification(&options.notifier, &title, &message)
        .map_err(HubError::NotDone)?;
    let alerted = WatchEvent::StallAlerted { since: quiet.since };
    append_watch_event(&watched.run, alerted, now)
}

/// Returns each `herdr-hub.*` folder in `runs_folder` whose log names a
/// hub, in folder order, split by whether Herdr lists that hub in
/// `agents`. `run_board` gathers what waits on the user from the runs
/// of running hubs, and its AWAY block reads the gone ones too.
///
/// # Errors
///
/// `HubError::File` when `runs_folder` cannot be read.
pub(crate) fn find_hub_runs(runs_folder: &Path, agents: &[Agent]) -> Result<HubRuns, HubError> {
    let mut failures = Vec::new();
    let mut live = Vec::new();
    let mut gone = Vec::new();
    let mut hubs = BTreeSet::new();
    for watched in find_watched_runs(runs_folder, agents, &mut failures)? {
        hubs.extend(watched.watch.hub.clone());
        if watched.hub.is_some() {
            live.push(watched.run);
        } else {
            gone.push(watched.run);
        }
    }
    Ok(HubRuns {
        live,
        gone,
        hubs,
        failures,
    })
}

/// Returns each `herdr-hub.*` folder in `runs_folder` whose hub Herdr
/// lists in `agents`, with that hub, in folder order. A folder whose
/// log cannot be read, or whose hub a newer folder names too, adds a
/// line `DIR: why` to `skipped`.
///
/// # Errors
///
/// `HubError::File` when `runs_folder` cannot be read.
pub(crate) fn find_open_hub_runs(
    runs_folder: &Path,
    agents: &[Agent],
    skipped: &mut Vec<String>,
) -> Result<Vec<(RunFolder, Agent)>, HubError> {
    let runs = find_watched_runs(runs_folder, agents, skipped)?;
    // Each run numbers its hubs from 1, so an ended run can name the
    // hub that a newer run has now.
    let is_newest: Vec<bool> = runs
        .iter()
        .map(|watched| !runs.iter().any(|other| names_hub_later(other, watched)))
        .collect();
    let mut open = Vec::new();
    for (watched, is_newest) in runs.into_iter().zip(is_newest) {
        let Some(hub) = watched.hub else {
            continue;
        };
        if is_newest {
            open.push((watched.run, hub));
        } else {
            let folder = watched.run.path().display();
            skipped.push(format!("{folder}: hub {} belongs to a newer run", hub.name));
        }
    }
    Ok(open)
}

/// Tells whether `other` names the same hub as `run` and named it
/// later, with the folder name breaking a tie.
fn names_hub_later(other: &WatchedRun, run: &WatchedRun) -> bool {
    other.watch.hub == run.watch.hub
        && (other.watch.hub_since, other.run.path()) > (run.watch.hub_since, run.run.path())
}

/// Returns the one `herdr-hub.*` folder in `runs_folder` whose log
/// names `hub` as the run's hub, or `None` when no folder or more than
/// one does.
///
/// # Errors
///
/// `HubError::File` when `runs_folder` cannot be read.
pub(crate) fn find_run_of_hub(runs_folder: &Path, hub: &str) -> Result<Option<PathBuf>, HubError> {
    let mut failures = Vec::new();
    let mut matching = find_watched_runs(runs_folder, &[], &mut failures)?
        .into_iter()
        .filter(|watched| watched.watch.hub.as_deref() == Some(hub));
    match (matching.next(), matching.next()) {
        (Some(watched), None) => Ok(Some(watched.run.path().to_owned())),
        _ => Ok(None),
    }
}

/// Returns each `herdr-hub.*` folder in `runs_folder` whose event log
/// names a hub, in folder order, with that hub when Herdr lists it. A
/// folder whose log cannot be read is left out, with its failure added
/// to `failures`.
fn find_watched_runs(
    runs_folder: &Path,
    agents: &[Agent],
    failures: &mut Vec<String>,
) -> Result<Vec<WatchedRun>, HubError> {
    let mut runs = Vec::new();
    for run in list_run_folders(runs_folder)? {
        let read =
            load_watch_memory(&run).and_then(|watch| Ok((hub_events::load_memory(&run)?, watch)));
        let (memory, watch) = match read {
            Ok(read) => read,
            Err(error) => {
                failures.push(describe_run_failure(&run, &error));
                continue;
            }
        };
        let Some(hub_name) = watch.hub.as_deref() else {
            continue;
        };
        let hub = agents.iter().find(|agent| agent.name == hub_name).cloned();
        runs.push(WatchedRun {
            run,
            memory,
            watch,
            hub,
        });
    }
    runs.sort_by(|left, right| left.run.path().cmp(right.run.path()));
    Ok(runs)
}

/// Returns the name each run in `runs_folder` gives its hub. A hub
/// that `hub watch start` named need not end in `-hub-N`.
///
/// # Errors
///
/// `HubError::File` when the folder or a run's log cannot be read.
pub(crate) fn list_run_hubs(runs_folder: &Path) -> Result<BTreeSet<String>, HubError> {
    let mut hubs = BTreeSet::new();
    for run in list_run_folders(runs_folder)? {
        if let Some(hub) = load_watch_memory(&run)?.hub {
            hubs.insert(hub);
        }
    }
    Ok(hubs)
}

/// Tells whether Herdr shows the agent idle or done.
fn is_idle(agent: &Agent) -> bool {
    matches!(agent.status, AgentStatus::Idle | AgentStatus::Done)
}

/// Names the hub that runs this command as the run's hub, then starts
/// `hub watch run` in the background unless a watch already runs on
/// this machine. The name goes to `events.jsonl`, so the watch serves
/// this run from its next check. The hub's session also goes to the
/// run folder, where the sidebar finds the front hub.
///
/// # Errors
///
/// `HubError::NotDone` when the run folder is not one the watch reads,
/// when no hub agent is found, and when the watch cannot start.
/// Herdr's failures, and `HubError::File` when the event log or the
/// recorded hub cannot be written.
pub fn run_watch_start(
    tools: &Tools<'_>,
    run: &RunFolder,
    start: &WatchStart,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    if !is_run_folder_in(run.path(), &start.runs_folder) {
        return Err(HubError::NotDone(format!(
            "hub watch reads only {}/{RUN_PREFIX}* folders",
            start.runs_folder.display()
        )));
    }
    let recorded = RecordedHub {
        session_id: tools.own_session.map(|own| own.id.clone()),
        program: tools.own_session.map(|own| own.program.to_saved_name()),
        pane_id: tools.own_pane.map(str::to_owned),
    };
    run.record_hub(&recorded)?;
    let hub = facts::find_own_agent(tools, tools.own_session)?;
    let started = WatchEvent::WatchStarted {
        hub: hub.name.clone(),
    };
    append_watch_event(run, started, now)?;
    if is_watch_running(tools.state_folder)? {
        return Ok(Outcome::from_line(format!(
            "hub watch runs; it watches the workers of {}",
            hub.name
        )));
    }
    start_watch_process(tools.state_folder, &start.program)
        .map_err(|reason| HubError::NotDone(format!("hub watch run did not start: {reason}")))?;
    Ok(Outcome::from_line(format!(
        "hub watch started; it watches the workers of {}",
        hub.name
    )))
}

/// Starts the watch again when the run has a hub and no watch runs, as
/// after a crash. `main` calls it after `run_report` and `run_wait`, so
/// a worker's next step brings a dead watch back. Returns the line to
/// add to their output, or `None` when nothing was started. A run with
/// no hub, such as a handoff folder or a test's folder, starts none.
pub fn restart_stopped_watch(
    run: &RunFolder,
    state_folder: &Path,
    program: &Path,
) -> Option<String> {
    let has_hub = load_watch_memory(run).is_ok_and(|watch| watch.hub.is_some());
    if !has_hub {
        return None;
    }
    let started = match is_watch_running(state_folder) {
        Ok(true) => return None,
        Ok(false) => start_watch_process(state_folder, program),
        Err(error) => Err(error.to_string()),
    };
    Some(match started {
        Ok(()) => "hub watch restarted".to_owned(),
        Err(reason) => format!("hub watch did not restart: {reason}"),
    })
}

/// Tells whether a watch holds this machine's watch lock now.
pub(crate) fn is_watch_running(state_folder: &Path) -> Result<bool, HubError> {
    run_folder::is_file_locked(&state_folder.join(WATCH_FOLDER).join(LOCK_FILE))
}

/// Starts `program` as `hub watch run` in the background, with its
/// output in the watch's log.
fn start_watch_process(state_folder: &Path, program: &Path) -> Result<(), String> {
    let folder = state_folder.join(WATCH_FOLDER);
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let args: [OsString; 2] = ["watch".into(), "run".into()];
    background::start_in_background(program, &args, &folder.join(LOG_FILE))
        .map(drop)
        .map_err(|error| error.to_string())
}
