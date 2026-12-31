//! Runs the jobs of the job file on their schedules. It runs them for
//! `hub watch`. Read `start_due_jobs`, which the watch calls once a
//! minute, then `run_job`, which runs one job as `hub watch job NAME`.
//! The job file is `~/.config/pde/hub-jobs.toml`, and a job in it
//! looks like this.
//!
//! ```toml
//! [[job]]
//! name = "clean"
//! every = "30m"
//! run = ["hub", "clean", "--open-runs"]
//! timeout = "10m"
//! ```
//!
//! `run_job` keeps its files in `~/.local/state/pde/hub/jobs`. They are
//! `runs.jsonl`, with one line per run, `logs/NAME.log`, with the last
//! run's output, and `running/NAME.lock`, which a runner holds while it
//! runs, and `running/NAME.json`, which marks a run going on. The watch
//! calls `prune_old_runs` once when it starts.

use std::ffi::{OsString, c_int};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use jiff::civil::Time;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use super::{background, phone};
use crate::shared::HubError;
use crate::shared::Outcome;
use crate::shared::run_folder;

/// How early a job counts as due. The runner records a run's start a
/// moment after the watch's check, so without it a job would often wait
/// one more minute.
const DUE_EARLY: SignedDuration = SignedDuration::from_secs(30);

/// How many runners one check starts. A job left over starts at the
/// next check.
const MAX_STARTS_PER_CHECK: usize = 2;

/// A job's timeout when the job file gives none.
const DEFAULT_TIMEOUT: SignedDuration = SignedDuration::from_mins(10);

/// How long a stopped job has to end after its signal, before SIGKILL.
const STOP_GRACE: Duration = Duration::from_secs(10);

/// The wait between checks on whether the job ended.
const EXIT_POLL: Duration = Duration::from_millis(100);

/// How much of the job's output its line in `runs.jsonl` keeps.
const TAIL_LINES: usize = 5;
const TAIL_LINE_CHARS: usize = 200;

/// How long `runs.jsonl` keeps a run, counted from its start.
const KEEP_RUNS_FOR: SignedDuration = SignedDuration::from_hours(90 * 24);

/// The signals the runner passes on to its job, with the names `kill`
/// takes.
const STOP_SIGNALS: [(c_int, &str); 3] = [(SIGINT, "INT"), (SIGTERM, "TERM"), (SIGHUP, "HUP")];

const RUNS_FILE: &str = "runs.jsonl";
const RUNNER_LOG: &str = "runner.log";

/// Where the job file and the runner's files are, built by `main`.
pub struct JobPaths {
    /// The job file, `~/.config/pde/hub-jobs.toml`.
    pub job_file: PathBuf,
    /// The runner's folder, `~/.local/state/pde/hub/jobs`.
    pub folder: PathBuf,
}

/// What the watch keeps from one job check to the next.
#[derive(Default)]
pub struct JobsMemory {
    /// The runners started and not yet seen to end. Each is reaped at a
    /// later check, so the long-running watch leaves no zombies.
    pub runners: Vec<Child>,
    /// The `BrokenFile::version` the phone last heard of.
    alerted_file: Option<String>,
}

/// Who started a run, kept in its record.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunBy {
    /// The watch, which passes `--by-watch`.
    Watch,
    /// A person who ran `hub watch job NAME`.
    Hand,
}

/// The job file. A file with no `[[job]]` table holds no jobs.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobFile {
    #[serde(default)]
    job: Vec<JobTable>,
}

/// One `[[job]]` table, as the file writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobTable {
    name: String,
    every: String,
    run: Vec<String>,
    timeout: Option<String>,
    /// Start only after no worker has worked for this long, such as
    /// `1h`.
    idle_for: Option<String>,
    /// Never start in this window of local time, such as `22:00-07:00`.
    quiet_hours: Option<String>,
    /// Start only while the user is away.
    when_away: Option<bool>,
}

/// One job, made from its table by `parse_job_table`.
struct Job {
    name: String,
    every: SignedDuration,
    /// The first item of the table's `run`, run with no shell.
    program: String,
    args: Vec<String>,
    timeout: SignedDuration,
    guards: JobGuards,
}

/// What must hold before the watch starts a due job. A job that names
/// no guard starts whenever it is due.
#[derive(Default)]
struct JobGuards {
    idle_for: Option<SignedDuration>,
    quiet_hours: Option<QuietHours>,
    when_away: bool,
}

/// A window of local time in which the watch starts no run of the job.
/// An `end` before `start` passes midnight, as `22:00-07:00` does.
struct QuietHours {
    start: Time,
    end: Time,
}

impl QuietHours {
    /// Tells whether `time` is in the window. The start is in it and
    /// the end is not.
    fn covers(&self, time: Time) -> bool {
        let is_after_start = time >= self.start;
        let is_before_end = time < self.end;
        let passes_midnight = self.end < self.start;
        if passes_midnight {
            return is_after_start || is_before_end;
        }
        is_after_start && is_before_end
    }
}

/// What the watch knows when it decides whether a job's guards hold.
pub struct JobFacts {
    /// The local time of day, which `quiet_hours` is read against.
    pub local_time: Time,
    /// How long no worker has worked, or `None` while one works or the
    /// watch cannot tell.
    pub no_work_for: Option<SignedDuration>,
    /// The away file says the user is away.
    pub user_away: bool,
}

/// A job file that cannot be read or does not parse.
struct BrokenFile {
    /// The file's text, or its read error. The phone hears once of each.
    version: String,
    /// Why the file is broken, with its path.
    why: String,
}

/// One line of `runs.jsonl`, for one run of a job.
#[derive(Serialize, Deserialize)]
struct RunRecord {
    job: String,
    by: RunBy,
    started: Timestamp,
    ended: Timestamp,
    result: RunResult,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exit: Option<i32>,
    /// The last lines of the command's output.
    #[serde(default)]
    tail: Vec<String>,
    /// The output file in the runner's folder, `logs/NAME.log`.
    log: String,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RunResult {
    Ok,
    Failed,
    TimedOut,
    /// The runner was stopped or ended before the command did, as when
    /// an install restarts `hub-watch`.
    Interrupted,
}

/// `running/NAME.json`, written when a run starts and removed once it
/// is recorded.
#[derive(Serialize, Deserialize)]
struct RunningFile {
    started: Timestamp,
    by: RunBy,
}

/// The one field of a `runs.jsonl` line that `prune_old_runs` reads.
#[derive(Deserialize)]
struct RunStart {
    started: Timestamp,
}

/// Starts `program watch job NAME --by-watch` in the background for each
/// due job whose runner is not running, at most `MAX_STARTS_PER_CHECK`,
/// and returns a line for each failure. A job is due when it never ran,
/// or its last run started about `every` ago, as `DUE_EARLY` says. A
/// due job waits while a guard it names does not hold, as
/// `do_guards_hold` says.
pub fn start_due_jobs(
    paths: &JobPaths,
    program: &Path,
    notifier: &Path,
    now: Timestamp,
    facts: &JobFacts,
    memory: &mut JobsMemory,
) -> Vec<String> {
    memory
        .runners
        .retain_mut(|runner| matches!(runner.try_wait(), Ok(None)));
    let jobs = match read_job_file(&paths.job_file) {
        Ok(jobs) => jobs,
        Err(broken) => return alert_broken_file_once(notifier, broken, memory),
    };
    memory.alerted_file = None;
    if jobs.is_empty() {
        return Vec::new();
    }
    let records = match read_records(&paths.folder) {
        Ok(records) => records,
        Err(error) => return vec![error.to_string()],
    };
    let mut failures = Vec::new();
    let mut starts = 0;
    for job in jobs {
        if starts == MAX_STARTS_PER_CHECK {
            break;
        }
        let last_started = records
            .iter()
            .filter(|record| record.job == job.name)
            .map(|record| record.started)
            .max();
        let is_due =
            last_started.is_none_or(|started| now.duration_since(started) >= job.every - DUE_EARLY);
        if !is_due {
            continue;
        }
        // A job held back stays due, so it starts in the first minute
        // its guards hold.
        if !do_guards_hold(&job.guards, facts) {
            continue;
        }
        match run_folder::is_file_locked(&make_lock_path(&paths.folder, &job.name)) {
            Ok(false) => {}
            Ok(true) => continue,
            Err(error) => {
                failures.push(error.to_string());
                continue;
            }
        }
        let args: [OsString; 4] = [
            "watch".into(),
            "job".into(),
            job.name.clone().into(),
            "--by-watch".into(),
        ];
        let started = fs::create_dir_all(&paths.folder).and_then(|()| {
            background::start_in_background(program, &args, &paths.folder.join(RUNNER_LOG))
        });
        match started {
            Ok(runner) => {
                memory.runners.push(runner);
                starts += 1;
            }
            Err(error) => failures.push(format!("job {} did not start: {error}", job.name)),
        }
    }
    failures
}

/// Runs job NAME once and adds the run to `runs.jsonl`, after recording
/// a run that an ended runner left as `interrupted`. Only a change
/// between `ok` and not `ok` alerts the phone, as `decide_alert` says.
///
/// `stop` holds the number of a signal the runner caught, or 0, as
/// `catch_stop_signals` sets it. A caught signal goes on to the job, and
/// the run is recorded as `interrupted`.
///
/// # Errors
///
/// `HubError::NotDone` when the job file cannot be read or checked, or
/// holds no job NAME. `HubError::File` when the runner's files cannot
/// be written.
pub fn run_job(
    paths: &JobPaths,
    notifier: &Path,
    name: &str,
    by: RunBy,
    now: Timestamp,
    stop: &AtomicUsize,
) -> Result<Outcome, HubError> {
    let jobs = read_job_file(&paths.job_file).map_err(|broken| HubError::NotDone(broken.why))?;
    let Some(job) = jobs.into_iter().find(|job| job.name == name) else {
        return Err(HubError::NotDone(format!(
            "no job {name} in {}",
            paths.job_file.display()
        )));
    };
    let running_folder = paths.folder.join("running");
    let logs_folder = paths.folder.join("logs");
    for folder in [&running_folder, &logs_folder] {
        fs::create_dir_all(folder).map_err(|source| HubError::File {
            path: folder.clone(),
            source,
        })?;
    }
    let Some(_lock) = run_folder::try_take_file_lock(&make_lock_path(&paths.folder, name))? else {
        return Ok(Outcome::from_line(format!("job {name} already runs")));
    };
    let mut lines = Vec::new();
    let running_file = running_folder.join(format!("{name}.json"));
    let log_name = format!("logs/{name}.log");
    if let Some(left) = read_running_file(&running_file, now, by)? {
        let interrupted = RunRecord {
            job: job.name.clone(),
            by: left.by,
            started: left.started,
            ended: now,
            result: RunResult::Interrupted,
            exit: None,
            tail: Vec::new(),
            log: log_name.clone(),
        };
        lines.push(describe_run(&interrupted));
        lines.extend(record_and_alert(paths, notifier, &interrupted)?);
    }
    let running = RunningFile { started: now, by };
    let text = serde_json::to_string(&running).map_err(|error| HubError::File {
        path: running_file.clone(),
        source: error.into(),
    })?;
    run_folder::write_file_whole(&running_file, &text)?;
    let log = paths.folder.join(&log_name);
    let (result, exit) = run_job_command(&job, &log, stop)?;
    let record = RunRecord {
        job: job.name,
        by,
        started: now,
        ended: Timestamp::now(),
        result,
        exit,
        tail: read_tail(&log),
        log: log_name,
    };
    lines.push(describe_run(&record));
    lines.extend(record_and_alert(paths, notifier, &record)?);
    fs::remove_file(&running_file).map_err(|source| HubError::File {
        path: running_file,
        source,
    })?;
    Ok(Outcome { lines })
}

/// Makes SIGINT, SIGTERM and SIGHUP store their number in the returned
/// flag instead of ending the runner, so `run_job` can pass the signal
/// on to its job and record the run.
///
/// # Errors
///
/// `HubError::NotDone` when a signal handler cannot be set.
pub fn catch_stop_signals() -> Result<Arc<AtomicUsize>, HubError> {
    let stop = Arc::new(AtomicUsize::new(0));
    for (signal, signal_name) in STOP_SIGNALS {
        signal_hook::flag::register_usize(signal, Arc::clone(&stop), signal as usize).map_err(
            |error| HubError::NotDone(format!("cannot catch SIG{signal_name}: {error}")),
        )?;
    }
    Ok(stop)
}

/// Removes the lines of `runs.jsonl` whose run started more than 90
/// days before `now`. Every other line stays as it is, even one this
/// version cannot read, such as a result a later version added. The
/// file is written again only when a line is that old.
///
/// # Errors
///
/// `HubError::File` when `runs.jsonl` cannot be read or written.
pub fn prune_old_runs(folder: &Path, now: Timestamp) -> Result<(), HubError> {
    let path = folder.join(RUNS_FILE);
    let text = read_runs_file(&path)?;
    let oldest_kept = now - KEEP_RUNS_FOR;
    let is_old = |line: &&str| {
        serde_json::from_str::<RunStart>(line).is_ok_and(|run| run.started < oldest_kept)
    };
    let (old, kept): (Vec<&str>, Vec<&str>) = text.lines().partition(is_old);
    if old.is_empty() {
        return Ok(());
    }
    let kept_text: String = kept.iter().map(|line| format!("{line}\n")).collect();
    run_folder::write_file_whole(&path, &kept_text)
}

/// Returns the line on a broken job file, and alerts the phone once for
/// each broken version. A failed alert still counts as sent, so a
/// broken phone hook cannot add a log line every minute.
fn alert_broken_file_once(
    notifier: &Path,
    broken: BrokenFile,
    memory: &mut JobsMemory,
) -> Vec<String> {
    let mut lines = vec![broken.why.clone()];
    if memory.alerted_file.as_ref() != Some(&broken.version) {
        let sent = phone::send_phone_notification(notifier, "hub job file is broken", &broken.why);
        if let Err(error) = sent {
            lines.push(format!("phone notification failed: {error}"));
        }
        memory.alerted_file = Some(broken.version);
    }
    lines
}

/// Reads and checks the job file. A missing file holds no jobs.
fn read_job_file(path: &Path) -> Result<Vec<Job>, BrokenFile> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            let why = format!("{}: {error}", path.display());
            return Err(BrokenFile {
                version: why.clone(),
                why,
            });
        }
    };
    parse_jobs(&text).map_err(|why| BrokenFile {
        version: text,
        why: format!("{}: {why}", path.display()),
    })
}

/// Tells whether each guard a job names holds now, so the watch may
/// start it. A job that `hub watch job` runs by hand is not asked.
fn do_guards_hold(guards: &JobGuards, facts: &JobFacts) -> bool {
    let is_idle_long_enough = guards.idle_for.is_none_or(|idle_for| {
        facts
            .no_work_for
            .is_some_and(|no_work_for| no_work_for >= idle_for)
    });
    let quiet_hours = guards.quiet_hours.as_ref();
    let is_quiet_now = quiet_hours.is_some_and(|quiet| quiet.covers(facts.local_time));
    let is_away_as_asked = !guards.when_away || facts.user_away;
    is_idle_long_enough && !is_quiet_now && is_away_as_asked
}

/// Parses the job file's text. One bad table, or a name that comes
/// twice, fails the whole file.
fn parse_jobs(text: &str) -> Result<Vec<Job>, String> {
    let file: JobFile = toml::from_str(text).map_err(|error| error.to_string())?;
    let mut jobs: Vec<Job> = Vec::new();
    for table in file.job {
        let job = parse_job_table(table)?;
        if jobs.iter().any(|seen| seen.name == job.name) {
            return Err(format!("job {} comes twice", job.name));
        }
        jobs.push(job);
    }
    Ok(jobs)
}

/// Checks one table and makes its job. The name becomes part of file
/// names, so it may hold only lowercase letters, digits and hyphens.
fn parse_job_table(table: JobTable) -> Result<Job, String> {
    let JobTable {
        name,
        every,
        run,
        timeout,
        idle_for,
        quiet_hours,
        when_away,
    } = table;
    let is_good_name = (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !is_good_name {
        return Err(format!(
            "job name {name:?} is not 1 to 32 lowercase letters, digits and hyphens"
        ));
    }
    let mut run = run.into_iter();
    let Some(program) = run.next() else {
        return Err(format!("job {name} has an empty run list"));
    };
    let args = run.collect();
    let every = parse_job_time(&name, "every", &every)?;
    let timeout = match timeout {
        Some(text) => parse_job_time(&name, "timeout", &text)?,
        None => DEFAULT_TIMEOUT,
    };
    let guards = JobGuards {
        idle_for: idle_for
            .map(|text| parse_job_time(&name, "idle_for", &text))
            .transpose()?,
        quiet_hours: quiet_hours
            .map(|text| parse_quiet_hours(&name, &text))
            .transpose()?,
        when_away: when_away.unwrap_or(false),
    };
    Ok(Job {
        name,
        every,
        program,
        args,
        timeout,
        guards,
    })
}

/// Reads a window of local time such as `22:00-07:00`. A window whose
/// two times are equal covers no time and is refused.
fn parse_quiet_hours(name: &str, text: &str) -> Result<QuietHours, String> {
    let refuse =
        || format!("job {name} has quiet_hours = {text:?}, not a window such as 22:00-07:00");
    let (start, end) = text.split_once('-').ok_or_else(refuse)?;
    let start = Time::strptime("%H:%M", start.trim()).map_err(|_| refuse())?;
    let end = Time::strptime("%H:%M", end.trim()).map_err(|_| refuse())?;
    if start == end {
        return Err(refuse());
    }
    Ok(QuietHours { start, end })
}

/// Reads a length of time longer than zero, such as `30m` or `2h`.
fn parse_job_time(name: &str, field: &str, text: &str) -> Result<SignedDuration, String> {
    match text.parse::<SignedDuration>() {
        Ok(time) if time.is_positive() => Ok(time),
        _ => Err(format!(
            "job {name} has {field} = {text:?}, not a time such as 30m or 2h"
        )),
    }
}

/// Returns the lock a runner holds while it runs job NAME.
fn make_lock_path(folder: &Path, name: &str) -> PathBuf {
    folder.join("running").join(format!("{name}.lock"))
}

/// Returns every record in `runs.jsonl`, oldest first. A line that does
/// not parse, such as one cut short by a full disk, is left out.
fn read_records(folder: &Path) -> Result<Vec<RunRecord>, HubError> {
    let text = read_runs_file(&folder.join(RUNS_FILE))?;
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}

/// Returns the text of `runs.jsonl` at `path`, or nothing when no run
/// was recorded yet.
fn read_runs_file(path: &Path) -> Result<String, HubError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(source) => Err(HubError::File {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Adds the record to `runs.jsonl` in one write, then sends the phone
/// notification `decide_alert` picks. Returns a line when the
/// notification failed, which leaves the record as it is.
fn record_and_alert(
    paths: &JobPaths,
    notifier: &Path,
    record: &RunRecord,
) -> Result<Option<String>, HubError> {
    let previous = read_records(&paths.folder)?
        .into_iter()
        .rev()
        .find(|earlier| earlier.job == record.job)
        .map(|earlier| earlier.result);
    let path = paths.folder.join(RUNS_FILE);
    let wrap_file_error = |source| HubError::File {
        path: path.clone(),
        source,
    };
    let line = serde_json::to_string(record).map_err(|error| wrap_file_error(error.into()))?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()))
        .map_err(wrap_file_error)?;
    let Some((title, message)) = decide_alert(previous, record) else {
        return Ok(None);
    };
    Ok(phone::send_phone_notification(notifier, &title, &message)
        .err()
        .map(|error| format!("phone notification failed: {error}")))
}

/// Picks the phone notification for a run, given the result of the
/// job's run before it. Only a change between `ok` and not `ok` sends
/// one, so a job that keeps failing sends one notification in all.
fn decide_alert(previous: Option<RunResult>, record: &RunRecord) -> Option<(String, String)> {
    let was_failing = previous.is_some_and(|result| result != RunResult::Ok);
    let job = &record.job;
    match (record.result, was_failing) {
        (RunResult::Ok, true) => Some((
            format!("hub job {job} works again"),
            "Its last run ended ok.".to_owned(),
        )),
        (RunResult::Ok, false) | (_, true) => None,
        (_, false) => Some((format!("hub job {job} failed"), describe_run(record))),
    }
}

/// Says how a run ended, with the last line of its output when it
/// failed, such as `job clean failed, exit 1: no herdr`.
fn describe_run(record: &RunRecord) -> String {
    let job = &record.job;
    let how = match (record.result, record.exit) {
        (RunResult::Ok, _) => return format!("job {job} ok"),
        (RunResult::Failed, Some(code)) => format!("failed, exit {code}"),
        (RunResult::Failed, None) => "failed".to_owned(),
        (RunResult::TimedOut, _) => "timed out".to_owned(),
        (RunResult::Interrupted, _) => "was interrupted".to_owned(),
    };
    match record.tail.last() {
        Some(last_line) => format!("job {job} {how}: {last_line}"),
        None => format!("job {job} {how}"),
    }
}

/// Returns the run left in `running/NAME.json`, or `None` when there is
/// none. A file that does not parse counts as a run left at `now` by
/// `by`.
fn read_running_file(
    path: &Path,
    now: Timestamp,
    by: RunBy,
) -> Result<Option<RunningFile>, HubError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(
            serde_json::from_str(&text).unwrap_or(RunningFile { started: now, by }),
        )),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(HubError::File {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Runs the job's command in a process group of its own, so the signals
/// that stop it also stop the programs it started. The command gets
/// `HUB_JOB=NAME` and no `HERDR_PANE_ID`, so a run by hand in a pane
/// matches the watch's.
fn run_job_command(
    job: &Job,
    log: &Path,
    stop: &AtomicUsize,
) -> Result<(RunResult, Option<i32>), HubError> {
    let wrap_file_error = |source| HubError::File {
        path: log.to_owned(),
        source,
    };
    let mut output = File::create(log).map_err(wrap_file_error)?;
    let errors = output.try_clone().map_err(wrap_file_error)?;
    // A signal caught while a left-over run was recorded must not start
    // a job only to stop it.
    if stop.load(Ordering::Relaxed) != 0 {
        return Ok((RunResult::Interrupted, None));
    }
    let spawned = Command::new(&job.program)
        .args(&job.args)
        .env("HUB_JOB", &job.name)
        .env_remove("HERDR_PANE_ID")
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(wrap_file_error)?)
        .stderr(errors)
        .process_group(0)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            writeln!(output, "cannot run {}: {error}", job.program).map_err(wrap_file_error)?;
            return Ok((RunResult::Failed, None));
        }
    };
    let deadline = Instant::now() + job.timeout.unsigned_abs();
    if let Some(status) = wait_until(&mut child, deadline, Some(stop)).map_err(wrap_file_error)? {
        let result = if status.success() {
            RunResult::Ok
        } else {
            RunResult::Failed
        };
        return Ok((result, status.code()));
    }
    // A caught signal goes on to the job as it is, and a timeout sends
    // SIGTERM.
    let caught = stop.load(Ordering::Relaxed);
    let (signal_name, result) = match find_signal_name(caught) {
        Some(signal_name) => (signal_name, RunResult::Interrupted),
        None => ("TERM", RunResult::TimedOut),
    };
    send_signal_to_group(child.id(), signal_name);
    let grace_end = Instant::now() + STOP_GRACE;
    if wait_until(&mut child, grace_end, None)
        .map_err(wrap_file_error)?
        .is_none()
    {
        send_signal_to_group(child.id(), "KILL");
        // Stops the command itself even when `kill` could not run.
        let _ = child.kill();
        child.wait().map_err(wrap_file_error)?;
    }
    Ok((result, None))
}

/// Returns the name `kill` takes for a signal in `STOP_SIGNALS`, such as
/// `TERM`, or `None` for 0 and any other number.
fn find_signal_name(signal: usize) -> Option<&'static str> {
    STOP_SIGNALS
        .iter()
        .find(|(number, _)| *number as usize == signal)
        .map(|(_, signal_name)| *signal_name)
}

/// Waits for the child to end until `deadline`, or until `stop` holds a
/// caught signal. Returns `None` when the child still runs then.
fn wait_until(
    child: &mut Child,
    deadline: Instant,
    stop: Option<&AtomicUsize>,
) -> io::Result<Option<ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let is_stopping = stop.is_some_and(|stop| stop.load(Ordering::Relaxed) != 0);
        if is_stopping || Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(EXIT_POLL);
    }
}

/// Sends SIGNAL, such as `TERM`, to each process in the group that
/// `group` leads, with `kill`. A group that already ended is no failure.
pub(super) fn send_signal_to_group(group: u32, signal: &str) {
    let _ = Command::new("kill")
        .args([format!("-{signal}"), "--".to_owned(), format!("-{group}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Returns the last lines of the job's output that hold text, each cut
/// to 200 characters. An output that cannot be read gives none.
fn read_tail(log: &Path) -> Vec<String> {
    let Ok(bytes) = fs::read(log) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..]
        .iter()
        .map(|line| line.chars().take(TAIL_LINE_CHARS).collect())
        .collect()
}
