//! Clears a network share that hangs, for `hub watch`. On such a share
//! every read and write waits in the kernel for good, and only ending
//! this PC's session on the server frees them. Read
//! `watch_share_in_background`, which `run_watch` starts once, then
//! `check_share`.
//!
//! The share file `~/.config/pde/hub-share.toml` turns the check on. It
//! names a probe, a command that reads a small file on the share, and
//! the clear command. Both run with no shell.
//!
//! ```toml
//! probe = ["cat", "/media/share/.hub-probe/probe.txt"]
//! clear = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "nas", "sudo", "-n", "/usr/local/bin/endsmbsession"]
//! ```
//!
//! With no share file the check does nothing.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;

use super::phone;

/// How often a probe starts.
const PROBE_EVERY: Duration = Duration::from_secs(60);

/// How long a probe may run before it counts as a miss. A read on a
/// working share takes well under a second.
const PROBE_LIMIT: Duration = Duration::from_secs(30);

/// How many misses in a row mean the share hangs.
const MISSES_TO_CLEAR: u32 = 2;

/// The shortest time between two clears, so a clear that does not help
/// is not run at every miss.
const CLEAR_AGAIN_AFTER: Duration = Duration::from_secs(10 * 60);

/// How many clears one hang gets. A share that three clears did not
/// fix needs the user.
const MAX_CLEARS_PER_HANG: u32 = 3;

/// How long the clear command may run.
const CLEAR_LIMIT: Duration = Duration::from_secs(30);

/// The wait between two checks on the share check's thread.
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// The wait between checks on whether the clear command ended.
const EXIT_POLL: Duration = Duration::from_millis(100);

/// The title of each notice that the share still hangs.
const NOT_CLEARED: &str = "Hung share not cleared";

/// Where the share check's files are, built by `main`.
#[derive(Clone)]
pub struct SharePaths {
    /// The share file, `~/.config/pde/hub-share.toml`.
    pub share_file: PathBuf,
    /// The output of the clear command's last run,
    /// `~/.local/state/pde/hub/share-clear.log`. Its modified time is
    /// the time of the last clear, so the wait between clears holds
    /// across a restart of the watch.
    pub clear_log: PathBuf,
}

/// What the share check keeps from one check to the next.
#[derive(Default)]
pub struct ShareMemory {
    /// The probe that runs, or a missed one that has not ended. No new
    /// probe starts while it runs, so a hung share holds one probe.
    probe: Option<Probe>,
    last_probe: Option<SystemTime>,
    /// The share file as read when the last probe started.
    config: Option<ShareConfig>,
    misses: u32,
    /// The clears since a probe last exited 0.
    clears_in_hang: u32,
    /// Whether the phone heard that this hang gets no more clears.
    told_stopped: bool,
    /// Whether a clear command succeeded and no probe has told yet
    /// whether the share answers.
    clear_unjudged: bool,
    /// The last problem logged, so a lasting one is logged once.
    problem: Option<String>,
}

/// A probe that runs.
struct Probe {
    child: Child,
    started: SystemTime,
    /// Whether this probe already counted as a miss.
    missed: bool,
}

/// What a probe told of the share.
enum ProbeResult {
    /// The probe exited 0.
    Answered,
    /// The probe ended with an error. A soft mount can end a stuck read
    /// this way while the server is down, so this ends no hang.
    Failed,
    Missed,
}

/// The share file, as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShareFile {
    probe: Vec<String>,
    clear: Vec<String>,
}

/// The share file's commands, made by `parse_share_file`.
struct ShareConfig {
    probe: RunList,
    clear: RunList,
}

/// A program and its arguments, run with no shell.
struct RunList {
    program: String,
    args: Vec<String>,
}

impl RunList {
    /// Reads FIELD of the share file, whose first item is the program.
    fn parse(field: &str, run: Vec<String>) -> Result<RunList, String> {
        let mut run = run.into_iter();
        let Some(program) = run.next() else {
            return Err(format!("{field} has an empty run list"));
        };
        Ok(RunList {
            program,
            args: run.collect(),
        })
    }

    /// Returns the command, with no input.
    fn to_command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args).stdin(Stdio::null());
        command
    }
}

/// Starts the share check on a thread of its own, which checks every
/// second. Another part of the watch, such as a `card` call, can wait
/// minutes on a hung share, and the clear must not wait with it.
/// Returns the receiver of the lines for the watch's log, which
/// `take_share_lines` reads. The thread sends only lines that exist,
/// and ends at its first send after the receiver is dropped.
pub(crate) fn watch_share_in_background(
    paths: SharePaths,
    notifier: PathBuf,
) -> mpsc::Receiver<Vec<String>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut memory = ShareMemory::default();
        loop {
            let lines = check_share(&paths, &notifier, &mut memory, SystemTime::now());
            let has_lines = !lines.is_empty();
            if has_lines && sender.send(lines).is_err() {
                return;
            }
            thread::sleep(CHECK_EVERY);
        }
    });
    receiver
}

/// Returns the lines the share thread sent since the last call. A
/// thread that ended, as after a panic, adds the same line at each
/// call, and the watch logs a line that lasts once.
pub(crate) fn take_share_lines(receiver: &mpsc::Receiver<Vec<String>>) -> Vec<String> {
    let mut lines = Vec::new();
    loop {
        match receiver.try_recv() {
            Ok(sent) => lines.extend(sent),
            Err(mpsc::TryRecvError::Empty) => return lines,
            Err(mpsc::TryRecvError::Disconnected) => {
                lines.push("share check stopped; restart hub-watch to start it".to_owned());
                return lines;
            }
        }
    }
}

/// Runs one check of the share at `now` and returns lines for the
/// watch's log. It starts a probe each minute, unless one still runs,
/// and never waits for one. A probe that runs 30 seconds counts as a
/// miss, and so does each minute it goes on. At the second miss in a
/// row it runs the clear command, at most once in 10 minutes and 3
/// times in one hang. A hang ends only when a probe exits 0. The phone
/// hears when the clear command fails, when the next probe still
/// misses, when clearing stops, and when the share answers again.
pub fn check_share(
    paths: &SharePaths,
    notifier: &Path,
    memory: &mut ShareMemory,
    now: SystemTime,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut result = memory.read_probe(now, &mut lines);
    let has_result = result.is_some();
    let is_due = memory.is_probe_due(now);
    if !has_result && is_due {
        memory.last_probe = Some(now);
        if memory.probe.is_some() {
            // A probe from before that still runs misses this minute
            // too.
            result = Some(ProbeResult::Missed);
        } else {
            memory.start_probe(paths, now, &mut lines);
        }
    }
    match result {
        Some(ProbeResult::Answered) => memory.record_answer(notifier, &mut lines),
        Some(ProbeResult::Missed) => memory.record_miss(paths, notifier, now, &mut lines),
        Some(ProbeResult::Failed) | None => {}
    }
    lines
}

impl ShareMemory {
    /// Returns what the running probe tells by `now`, once. A probe
    /// that ran `PROBE_LIMIT` missed. One that ended with an error adds
    /// a line once while the error lasts.
    fn read_probe(&mut self, now: SystemTime, lines: &mut Vec<String>) -> Option<ProbeResult> {
        let probe = self.probe.as_mut()?;
        match probe.child.try_wait() {
            Ok(None) => {
                let is_late = measure_time_since(now, probe.started) >= PROBE_LIMIT;
                if probe.missed || !is_late {
                    return None;
                }
                probe.missed = true;
                Some(ProbeResult::Missed)
            }
            Ok(Some(status)) => {
                self.probe = None;
                if status.success() {
                    self.problem = None;
                    return Some(ProbeResult::Answered);
                }
                self.report_problem(format!("share probe ended with {status}"), lines);
                Some(ProbeResult::Failed)
            }
            // A probe the watch cannot wait for counts as ended, not as
            // a hung share.
            Err(error) => {
                self.probe = None;
                self.report_problem(format!("cannot wait for the share probe: {error}"), lines);
                Some(ProbeResult::Failed)
            }
        }
    }

    /// Tells whether a minute passed since the last probe started.
    fn is_probe_due(&self, now: SystemTime) -> bool {
        self.last_probe
            .is_none_or(|last| measure_time_since(now, last) >= PROBE_EVERY)
    }

    /// Reads the share file and starts its probe. Without the file it
    /// starts nothing and forgets the misses.
    fn start_probe(&mut self, paths: &SharePaths, now: SystemTime, lines: &mut Vec<String>) {
        let config = match read_share_file(&paths.share_file) {
            Ok(Some(config)) => config,
            Ok(None) => {
                self.config = None;
                self.misses = 0;
                return;
            }
            Err(why) => {
                self.report_problem(why, lines);
                return;
            }
        };
        // The probe's output is never read, so a probe stuck in the
        // kernel holds no pipe that the watch waits on.
        let started = config
            .probe
            .to_command()
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match started {
            Ok(child) => {
                self.probe = Some(Probe {
                    child,
                    started: now,
                    missed: false,
                });
            }
            Err(error) => {
                let program = &config.probe.program;
                self.report_problem(
                    format!("share probe {program} did not start: {error}"),
                    lines,
                );
            }
        }
        self.config = Some(config);
    }

    /// Counts a miss. At the second in a row it runs the clear command,
    /// unless `share-clear.log` changed less than 10 minutes ago. After
    /// 3 clears in one hang it tells the phone once and clears no more.
    /// A clear command that fails tells the phone at once. One that
    /// succeeds waits for the next probe to tell whether the share
    /// answers.
    fn record_miss(
        &mut self,
        paths: &SharePaths,
        notifier: &Path,
        now: SystemTime,
        lines: &mut Vec<String>,
    ) {
        self.misses += 1;
        if self.clear_unjudged {
            self.clear_unjudged = false;
            let message = "The clear command ran, but the share still gives no answer.";
            notify_phone(notifier, NOT_CLEARED, message, lines);
        }
        let is_hung = self.misses >= MISSES_TO_CLEAR;
        let may_clear = read_last_clear(&paths.clear_log)
            .is_none_or(|cleared| measure_time_since(now, cleared) >= CLEAR_AGAIN_AFTER);
        let Some(config) = &self.config else {
            return;
        };
        if !is_hung || !may_clear {
            return;
        }
        if self.clears_in_hang >= MAX_CLEARS_PER_HANG {
            if !self.told_stopped {
                self.told_stopped = true;
                lines.push(format!(
                    "share still gives no answer after {MAX_CLEARS_PER_HANG} clears; stopped clearing"
                ));
                let message = "The share still gives no answer after 3 clears. \
                    The watch clears it again only after the share answers.";
                notify_phone(notifier, "Share clearing stopped", message, lines);
            }
            return;
        }
        self.clears_in_hang += 1;
        lines.push(format!(
            "share gave no answer {} times in a row; ran {}",
            self.misses, config.clear.program
        ));
        match run_clear(&config.clear, &paths.clear_log, now) {
            Ok(()) => self.clear_unjudged = true,
            Err(error) => {
                let message = format!("The clear command failed: {error}.");
                notify_phone(notifier, NOT_CLEARED, &message, lines);
            }
        }
    }

    /// Ends the hang after a probe that exited 0, and tells the phone
    /// when the share answers after a clear.
    fn record_answer(&mut self, notifier: &Path, lines: &mut Vec<String>) {
        self.misses = 0;
        self.clear_unjudged = false;
        self.told_stopped = false;
        if self.clears_in_hang > 0 {
            self.clears_in_hang = 0;
            let message = "The share hung, and it answers again since the clear command ran.";
            notify_phone(notifier, "Share answers again", message, lines);
        }
    }

    /// Adds PROBLEM to `lines` unless it is the last problem added.
    fn report_problem(&mut self, problem: String, lines: &mut Vec<String>) {
        if self.problem.as_ref() != Some(&problem) {
            lines.push(problem.clone());
            self.problem = Some(problem);
        }
    }
}

/// Returns how long after `earlier` the time `now` is, or zero when the
/// clock went back.
fn measure_time_since(now: SystemTime, earlier: SystemTime) -> Duration {
    now.duration_since(earlier).unwrap_or(Duration::ZERO)
}

/// Returns the time of the last clear, the modified time of the clear
/// log, or `None` when no clear ever ran.
fn read_last_clear(clear_log: &Path) -> Option<SystemTime> {
    fs::metadata(clear_log)
        .and_then(|meta| meta.modified())
        .ok()
}

/// Reads the share file, or returns `None` when there is none. A
/// failure names the file.
fn read_share_file(path: &Path) -> Result<Option<ShareConfig>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    parse_share_file(&text)
        .map(Some)
        .map_err(|why| format!("{}: {why}", path.display()))
}

/// Parses the share file's text. Both run lists must name a program.
fn parse_share_file(text: &str) -> Result<ShareConfig, String> {
    let file: ShareFile = toml::from_str(text).map_err(|error| error.to_string())?;
    Ok(ShareConfig {
        probe: RunList::parse("probe", file.probe)?,
        clear: RunList::parse("clear", file.clear)?,
    })
}

/// Runs the clear command with its output in `log`, then sets the
/// log's modified time to `now`, the time of this clear. A failure
/// says why the command did not start, ran too long or failed, with
/// the last line of its output, such as `sudo: a password is required`.
fn run_clear(clear: &RunList, log: &Path, now: SystemTime) -> Result<(), String> {
    let cannot_write = |error: io::Error| format!("cannot write {}: {error}", log.display());
    let output = File::create(log).map_err(cannot_write)?;
    let result = run_clear_command(clear, &output, log);
    // When this fails, the last write's time stands in, which is a few
    // seconds later.
    let _ = output.set_modified(now);
    result
}

/// Runs the clear command with its output going to `output`, the open
/// file `log`, and stops it after 30 seconds.
fn run_clear_command(clear: &RunList, output: &File, log: &Path) -> Result<(), String> {
    let program = &clear.program;
    let cannot_write = |error: io::Error| format!("cannot write {}: {error}", log.display());
    let mut child = clear
        .to_command()
        .stdout(output.try_clone().map_err(cannot_write)?)
        .stderr(output.try_clone().map_err(cannot_write)?)
        .spawn()
        .map_err(|error| format!("cannot run {program}: {error}"))?;
    let deadline = Instant::now() + CLEAR_LIMIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(EXIT_POLL),
            Ok(None) => {
                // A program that ended just now cannot be killed, which
                // is no failure.
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "{program} ran past {} seconds and was stopped",
                    CLEAR_LIMIT.as_secs()
                ));
            }
            Err(error) => return Err(format!("cannot wait for {program}: {error}")),
        }
    };
    if status.success() {
        return Ok(());
    }
    match read_last_line(log) {
        Some(line) => Err(format!("{program} ended with {status}: {line}")),
        None => Err(format!("{program} ended with {status}")),
    }
}

/// Returns the last line of `log` that holds text, or `None` when the
/// file cannot be read or holds none.
fn read_last_line(log: &Path) -> Option<String> {
    let bytes = fs::read(log).ok()?;
    String::from_utf8_lossy(&bytes)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_owned())
}

/// Sends the phone a notice, or adds a line to `lines` when it cannot.
fn notify_phone(notifier: &Path, title: &str, message: &str, lines: &mut Vec<String>) {
    if let Err(error) = phone::send_phone_notification(notifier, title, message) {
        lines.push(format!("share notice not sent: {error}"));
    }
}
