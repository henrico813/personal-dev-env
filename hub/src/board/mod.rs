//! Does the work of `hub board`. The board is a full-screen view of the
//! user's cards, sessions and machine gauges, sized for a phone first.
//! It opens on a first screen of what waits on the user, what happened
//! since the last visit, what is at work, what is in review and how
//! many todo cards can start. Read `run_board` and `print_board` first,
//! `control.rs` for the JSON that agents read, `board_json.rs` for the
//! one read `--json` prints, and `listen.rs` for the socket an agent
//! drives the live board through.
//!
//! Only the live board saves when the user last used it, in `seen.rs`.
//! `--print`, `--dump`, `--control` and `--json` read that time but
//! never write it, so an agent's look at the board does not hide news
//! from the user. The live board also saves each read, in
//! `snapshot.rs`, and draws the last saved one while its first read
//! runs.
//!
//! A second thread reads the hubs' state every 10 seconds, or at once
//! when the user presses r. A read calls Herdr, `card` and OpenCode
//! and can take half a minute, so the keys and the mouse would freeze if
//! the drawing thread waited for it. For the same reason, a details
//! page reads its card's note and timeline on a thread of its own.
//! The reading thread also runs a jump to a session, the clean pass
//! after c and y, and a todo card's start after s and Enter.

mod board_json;
pub(crate) mod card_state;
mod control;
mod draw;
mod elements;
mod glance;
mod groups;
mod listen;
mod machine;
mod panels;
pub(crate) mod pull_request_list;
pub(crate) mod queue;
mod seen;
mod sessions;
mod since;
mod since_events;
pub(crate) mod snapshot;
mod terminal;
mod view;

use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};
use serde::Deserialize;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use crate::external::cards::{CardCli, CardKey, Cards};
use crate::history::card_events::{TimelineEntry, build_timeline};
use crate::sessions::{closing, starting};
use crate::shared::Outcome;
use crate::shared::run_folder::RunFolder;
use crate::shared::{HubError, OwnedTools, Tools};
use listen::StepListener;
use queue::{BoardReading, read_board_reading};
use seen::Visits;
use terminal::Screen;
use view::{Board, CardReading, Step};

pub use view::StartPlan;

pub use board_json::print_board_json;
pub(crate) use board_json::read_card_state_lines;
pub use control::{control_board, dump_board};
pub use listen::send_step;
pub use queue::Hubs;

/// How long the board waits for input before it checks for a stop
/// signal or a new read again.
const POLL: Duration = Duration::from_millis(200);

/// How long the reader waits between reads when nobody presses r.
const REFRESH: Duration = Duration::from_secs(10);

/// How long the board has to end after a stop signal before
/// `exit_if_stuck` ends the process.
const STOP_WAIT: Duration = Duration::from_secs(1);

/// The size `--print`, `--dump` and `--control` draw, given as `40x16`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenSize {
    pub columns: u16,
    pub rows: u16,
}

/// What the board asks its reader thread to do.
#[derive(Debug, PartialEq, Eq)]
enum Job {
    /// Fetch the hubs' state again now.
    Read,
    /// Show this session in Herdr.
    Jump(String),
    /// Run the clean pass on these sessions only, in the first of these
    /// runs, as `run_clean_listed` does.
    Clean {
        runs: Vec<PathBuf>,
        names: Vec<String>,
    },
    /// Pick the one run of these that is not an auto run, and read
    /// there the model that would start this card's worker, with a
    /// dry run of `starting::run_start`.
    PreviewStart { runs: Vec<PathBuf>, key: CardKey },
    /// Start this card's worker on this model in this run.
    StartCard {
        run: PathBuf,
        key: CardKey,
        model: String,
    },
}

/// What the reader thread sends back to the board.
enum Reply {
    /// Boxed, since a board reading is far larger than the other
    /// replies.
    Reading(Box<Result<BoardReading, String>>),
    /// A jump failed, with the reason.
    JumpFailed(String),
    /// The clean pass's lines, or why it could not run.
    Cleaned(Vec<String>),
    /// The run and model read for this card's start, or why the card
    /// cannot start.
    StartPreviewed(CardKey, Result<StartPlan, String>),
    /// A start's lines, or why it failed.
    Started(Vec<String>),
}

/// What s shows on a todo card's page when every running hub is an
/// auto run, which the board never starts a card in.
const ONLY_AUTO_RUNS: &str = "only auto runs running; use hub start --run DIR";

/// The line a dry run of `starting::run_start` prints, such as
/// `{"handoff":"PATH","model":"MODEL"}`. The board reads only the
/// model.
#[derive(Deserialize)]
struct StartPreview {
    model: String,
}

/// Reads `COLSxROWS`, such as `40x16`, with neither number zero.
impl FromStr for ScreenSize {
    type Err = String;

    fn from_str(text: &str) -> Result<ScreenSize, String> {
        let parsed = text
            .split_once('x')
            .and_then(|(columns, rows)| Some((columns.parse().ok()?, rows.parse().ok()?)));
        match parsed {
            Some((columns, rows)) if columns > 0 && rows > 0 => Ok(ScreenSize { columns, rows }),
            _ => Err(format!("{text} is not a size such as 40x16")),
        }
    }
}

/// Shows the board until the user quits or a signal stops it. With
/// `listen`, it also follows the steps `send_step` sends, as if the user
/// tapped or pressed them.
///
/// # Errors
///
/// `HubError::Usage` when standard input or output is not a terminal,
/// or with `listen` when another board listens.
/// `HubError::File` when the terminal cannot be read or drawn on, or
/// the socket cannot be made. `HubError::NotDone` when the reader
/// thread stops, which only a panic in it causes.
pub fn run_board(
    tools: OwnedTools,
    hubs: Hubs,
    time_zone: TimeZone,
    listen: bool,
) -> Result<Outcome, HubError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(HubError::Usage("board needs a terminal".to_owned()));
    }
    // Dropping the listener when the board ends removes its socket.
    let listener = if listen {
        Some(StepListener::start(&tools.state_folder)?)
    } else {
        None
    };
    // A signal only sets the flag, so the loop ends and dropping the
    // screen puts the terminal back. When the loop is stuck on a closed
    // terminal, `exit_if_stuck` ends the process instead.
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGTERM, SIGHUP, SIGINT] {
        signal_hook::flag::register(signal, Arc::clone(&stop)).map_err(wrap_terminal_error)?;
    }
    let socket = listener
        .as_ref()
        .map(|(listener, _)| listener.path().to_owned());
    exit_if_stuck(Arc::clone(&stop), socket);
    let (reply_sender, replies) = mpsc::channel();
    let (jobs, job_receiver) = mpsc::channel();
    let (note_sender, notes) = mpsc::channel();
    let card_reader = CardReader {
        cards: tools.cards.clone(),
        runs_folder: tools.runs_folder.clone(),
        time_zone: time_zone.clone(),
    };
    let mut visits = Visits::start(&tools.state_folder, Timestamp::now());
    let saved = snapshot::load_snapshot(&tools.state_folder);
    // The thread is never joined, so q quits at once even while a read
    // runs. The thread ends at its next send or wait after the
    // channels close, or with the process.
    let reader_time_zone = time_zone.clone();
    thread::spawn(move || {
        read_until_closed(
            &tools,
            &hubs,
            &reader_time_zone,
            &reply_sender,
            &job_receiver,
        );
    });

    // NO_COLOR set to any value but empty turns colors off, as
    // https://no-color.org asks.
    let color = std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty());
    let mut board = Board::new(color);
    if let Some(queue) = saved {
        board.show_saved_reading(queue);
    }
    board.show_visit(visits.since(), visits.measure_time_away(), &time_zone);
    let mut screen = Screen::start().map_err(wrap_terminal_error)?;
    screen.draw(&mut board).map_err(wrap_terminal_error)?;
    'board: while !stop.load(Ordering::Relaxed) {
        let mut changed = false;
        while let Ok((key, read)) = notes.try_recv() {
            board.show_card_reading(&key, read);
            changed = true;
        }
        loop {
            match replies.try_recv() {
                Ok(Reply::Reading(reading)) => {
                    board.show_reading(*reading);
                    changed = true;
                }
                Ok(Reply::JumpFailed(reason)) => {
                    board.show_status(format!("jump failed: {reason}"));
                    changed = true;
                }
                Ok(Reply::Cleaned(lines)) => {
                    board.show_clean_output(lines);
                    changed = true;
                }
                Ok(Reply::StartPreviewed(key, plan)) => {
                    board.show_start_preview(&key, plan, Instant::now());
                    changed = true;
                }
                Ok(Reply::Started(lines)) => {
                    board.show_start_output(lines);
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                // The panic hook already put the terminal back, so
                // drawing on would write over the shell.
                Err(TryRecvError::Disconnected) => {
                    return Err(HubError::NotDone("the board's reader stopped".to_owned()));
                }
            }
        }
        if event::poll(POLL).map_err(wrap_terminal_error)? {
            let input = event::read().map_err(wrap_terminal_error)?;
            // Steps an agent sends through `--listen` do not count as
            // the user's, and neither does a resize.
            if matches!(input, event::Event::Key(_) | event::Event::Mouse(_)) {
                note_user_input(&mut visits, &mut board, &time_zone);
            }
            let step = board.handle_input(&input);
            if !follow_step(step, &mut board, &jobs, &card_reader, &note_sender) {
                break;
            }
            changed = true;
        }
        if let Some((_, steps)) = &listener {
            for sent in steps.try_iter() {
                let (going, reply) =
                    control::answer_sent_step(&mut board, &sent.text, |board, step| {
                        let going = follow_step(step, board, &jobs, &card_reader, &note_sender);
                        if going {
                            screen.draw(board).map_err(wrap_terminal_error)?;
                        }
                        Ok(going)
                    })?;
                sent.answer(&reply);
                if !going {
                    break 'board;
                }
            }
        }
        if changed {
            screen.draw(&mut board).map_err(wrap_terminal_error)?;
        }
    }
    drop(screen);
    let lines = match visits.save_last_input(Timestamp::now()) {
        Ok(()) => Vec::new(),
        Err(error) => vec![format!(
            "could not save when you last used the board: {error}"
        )],
    };
    Ok(Outcome { lines })
}

/// Notes the user's key or tap in `visits`, shows a new visit's SINCE
/// YOU LEFT on `board`, and saves the time when it is due. A failed
/// save shows on the board, which goes on.
fn note_user_input(visits: &mut Visits, board: &mut Board, time_zone: &TimeZone) {
    let now = Timestamp::now();
    if visits.note_input(now) {
        board.show_visit(visits.since(), visits.measure_time_away(), time_zone);
    }
    if let Err(error) = visits.save_if_due(now) {
        board.show_status(format!("last use not saved: {error}"));
    }
}

/// Reads the hubs' state once and returns the board's first screen as
/// text, `size` large, with no terminal needed.
///
/// # Errors
///
/// `HubError::Herdr` when Herdr cannot list the agents, and
/// `HubError::File` when a run folder file cannot be read.
pub fn print_board(
    tools: &Tools<'_>,
    hubs: &Hubs,
    time_zone: &TimeZone,
    size: ScreenSize,
) -> Result<Outcome, HubError> {
    let mut board = control::make_read_only_board(tools, time_zone);
    board.show_reading(Ok(read_board_reading(tools, hubs, time_zone)?));
    Ok(Outcome {
        lines: board.render_lines(size.columns, size.rows),
    })
}

/// Ends the process when the board has not ended `STOP_WAIT` after
/// `stop` is set, removing `socket` first. Once the terminal closes,
/// crossterm 0.29 spins inside `event::poll`, so the loop never sees
/// `stop` and would hold `board.sock` at full CPU.
fn exit_if_stuck(stop: Arc<AtomicBool>, socket: Option<PathBuf>) {
    // A board that ends in time exits with the process, so this thread
    // is never joined.
    thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            thread::sleep(POLL);
        }
        thread::sleep(STOP_WAIT);
        if let Some(path) = socket {
            let _ = fs::remove_file(path);
        }
        terminal::restore_terminal();
        std::process::exit(1);
    });
}

/// Does what `step` asks beyond the board itself, such as a read or a
/// jump, and returns false when the board quits.
fn follow_step(
    step: Step,
    board: &mut Board,
    jobs: &Sender<Job>,
    card_reader: &CardReader,
    notes: &Sender<(CardKey, Result<CardReading, String>)>,
) -> bool {
    match step {
        Step::Quit => return false,
        Step::Refresh => {
            board.note_reading();
            // A send fails only when the reader has stopped.
            let _ = jobs.send(Job::Read);
        }
        Step::Jump(name) => {
            let _ = jobs.send(Job::Jump(name));
        }
        Step::Clean { runs, names } => {
            let _ = jobs.send(Job::Clean { runs, names });
        }
        Step::PreviewStart { runs, key } => {
            let _ = jobs.send(Job::PreviewStart { runs, key });
        }
        Step::StartCard { run, key, model } => {
            let _ = jobs.send(Job::StartCard { run, key, model });
        }
        Step::ReadCard(key) => read_card_aside(card_reader, key, notes),
        Step::Stay => {}
    }
    true
}

/// Sends a read, then runs jobs until one asks for a read or
/// `REFRESH` passes. Stops when the board stops listening.
fn read_until_closed(
    tools: &OwnedTools,
    hubs: &Hubs,
    time_zone: &TimeZone,
    replies: &Sender<Reply>,
    jobs: &Receiver<Job>,
) {
    let tools = tools.lend();
    loop {
        let reading = read_board_reading(&tools, hubs, time_zone).map(|mut queue| {
            if let Err(error) = snapshot::save_snapshot(tools.state_folder, &queue) {
                queue.problems.push(format!("snapshot: {error}"));
            }
            queue
        });
        let reading = reading.map_err(|error| error.to_string());
        if replies.send(Reply::Reading(Box::new(reading))).is_err() {
            return;
        }
        let next_read = Instant::now() + REFRESH;
        // Presses of r during the read ask for the read just sent.
        let mut read_again = false;
        for job in jobs.try_iter().filter(|job| *job != Job::Read) {
            read_again |= run_job(&tools, time_zone, job, replies);
        }
        while !read_again {
            let wait = next_read.saturating_duration_since(Instant::now());
            read_again = match jobs.recv_timeout(wait) {
                Ok(job) => run_job(&tools, time_zone, job, replies),
                Err(RecvTimeoutError::Timeout) => true,
                Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    }
}

/// Runs one job and returns whether the board should read again.
fn run_job(tools: &Tools<'_>, time_zone: &TimeZone, job: Job, replies: &Sender<Reply>) -> bool {
    match job {
        Job::Read => true,
        Job::Jump(name) => {
            if let Err(error) = tools.herdr.focus_agent(&name) {
                // A send fails only after the board has quit.
                let _ = replies.send(Reply::JumpFailed(error.to_string()));
            }
            false
        }
        Job::Clean { runs, names } => {
            let lines = clean_listed_sessions(tools, time_zone, &runs, &names);
            let _ = replies.send(Reply::Cleaned(lines));
            true
        }
        Job::PreviewStart { runs, key } => {
            let plan = read_start_model(tools, time_zone, &runs, &key);
            let _ = replies.send(Reply::StartPreviewed(key, plan));
            false
        }
        Job::StartCard { run, key, model } => {
            let lines = start_confirmed_card(tools, time_zone, &run, &key, model);
            let _ = replies.send(Reply::Started(lines));
            true
        }
    }
}

/// Returns the run and the model a start of `key` from the board
/// would use, or why the card cannot start. The run is the one of
/// `runs` that is not an auto run, and the model comes from a dry run
/// there, which moves no card and starts no worker.
pub fn read_start_model(
    tools: &Tools<'_>,
    time_zone: &TimeZone,
    runs: &[PathBuf],
    key: &CardKey,
) -> Result<StartPlan, String> {
    let run = pick_start_run(runs)?;
    let options = starting::StartOptions {
        role: starting::Role::Impl,
        model: None,
        dry_run: true,
        json: true,
    };
    let lines = run_card_start(tools, time_zone, &run, key, &options)?;
    let preview = lines
        .first()
        .and_then(|line| serde_json::from_str::<StartPreview>(line).ok());
    let model = preview
        .map(|preview| preview.model)
        .ok_or_else(|| "hub start gave no model".to_owned())?;
    Ok(StartPlan { run, model })
}

/// Returns the one run of `runs` that is not an auto run, or the line
/// that says why none or several are left. Unlike `hub start` without
/// `--run`, it never picks among resting folders, so a board start
/// cannot land in an auto run.
fn pick_start_run(runs: &[PathBuf]) -> Result<PathBuf, String> {
    let mut own_runs = Vec::new();
    for run in runs {
        let is_auto_run = RunFolder::open(run)
            .and_then(|folder| folder.is_approved_auto_run())
            .map_err(|error| error.to_string())?;
        if !is_auto_run {
            own_runs.push(run);
        }
    }
    match own_runs.as_slice() {
        [run] => Ok((*run).clone()),
        [] => Err(ONLY_AUTO_RUNS.to_owned()),
        several => Err(format!(
            "{} hubs running; use hub start --run DIR",
            several.len()
        )),
    }
}

/// Starts `key`'s worker on `model`, both of which the start dialog
/// showed, in `run`, where that model was read. Returns the start's
/// lines or why it failed.
pub fn start_confirmed_card(
    tools: &Tools<'_>,
    time_zone: &TimeZone,
    run: &Path,
    key: &CardKey,
    model: String,
) -> Vec<String> {
    let options = starting::StartOptions {
        role: starting::Role::Impl,
        model: Some(model),
        dry_run: false,
        json: false,
    };
    run_card_start(tools, time_zone, run, key, &options)
        .unwrap_or_else(|reason| vec![format!("start failed: {reason}")])
}

/// Runs `starting::run_start` for `key` in `run` with `options`, and
/// returns its lines or the error's text.
fn run_card_start(
    tools: &Tools<'_>,
    time_zone: &TimeZone,
    run: &Path,
    key: &CardKey,
    options: &starting::StartOptions,
) -> Result<Vec<String>, String> {
    let now = Timestamp::now().to_zoned(time_zone.clone());
    let started = RunFolder::open(run)
        .and_then(|folder| starting::run_start(tools, &folder, key, options, &now));
    started
        .map(|outcome| outcome.lines)
        .map_err(|error| error.to_string())
}

/// Runs the clean pass on `names` in the first of `runs`, the runs the
/// clean dialog listed them from, and returns its lines or why it could
/// not run.
fn clean_listed_sessions(
    tools: &Tools<'_>,
    time_zone: &TimeZone,
    runs: &[PathBuf],
    names: &[String],
) -> Vec<String> {
    let now = Timestamp::now().to_zoned(time_zone.clone());
    let opened: Result<Vec<RunFolder>, HubError> =
        runs.iter().map(|run| RunFolder::open(run)).collect();
    let cleaned = opened.and_then(|opened| match opened.split_first() {
        Some((run, other_runs)) => closing::run_clean_listed(tools, run, other_runs, names, &now),
        None => Err(HubError::NotDone("no hub running".to_owned())),
    });
    cleaned.map_or_else(
        |error| vec![format!("clean failed: {error}")],
        |outcome| outcome.lines,
    )
}

/// What reading a card for a details page needs. The reading thread
/// owns the board's tools, so the board keeps its own copies of these.
struct CardReader {
    cards: CardCli,
    /// `~/.local/state`, which holds each hub's run folder.
    runs_folder: PathBuf,
    time_zone: TimeZone,
}

/// Reads one card's note and timeline on a new thread and sends them
/// with the card's key. Like the reading thread, it is never joined,
/// so q quits at once.
fn read_card_aside(
    card_reader: &CardReader,
    key: CardKey,
    notes: &Sender<(CardKey, Result<CardReading, String>)>,
) {
    let cards = card_reader.cards.clone();
    let runs_folder = card_reader.runs_folder.clone();
    let time_zone = card_reader.time_zone.clone();
    let notes = notes.clone();
    thread::spawn(move || {
        let now = Timestamp::now().to_zoned(time_zone);
        let read = read_card_and_timeline(&cards, &key, &runs_folder, &now);
        // A send fails only after the board has quit.
        let _ = notes.send((key, read));
    });
}

/// Reads a card's note and builds its timeline for a details page,
/// once each time the page opens and never on the 10-second read. A
/// timeline that cannot be built becomes one line that says why, so
/// the page still shows the note.
fn read_card_and_timeline(
    cards: &dyn Cards,
    key: &CardKey,
    runs_folder: &Path,
    now: &Zoned,
) -> Result<CardReading, String> {
    let note = cards.read_card(key).map_err(|error| error.to_string())?;
    let timeline = match build_timeline(key, &note, runs_folder, now) {
        Ok(entries) => entries.iter().map(TimelineEntry::format_line).collect(),
        Err(error) => vec![format!("could not read the timeline: {error}")],
    };
    Ok(CardReading { note, timeline })
}

/// Wraps a terminal read or write failure for `main` to print.
fn wrap_terminal_error(source: io::Error) -> HubError {
    HubError::File {
        path: PathBuf::from("the terminal"),
        source,
    }
}
