//! Runs `hub board`, a full-screen view of the user's cards,
//! sessions and machine gauges, sized for a phone first. It opens on a
//! first screen of what waits on the user, what happened since the
//! last visit, what is at work, what is in review and how many todo
//! cards can start. Read `run_board` and `print_board` first,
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
//! page reads its card's note on a thread of its own. The reading
//! thread also runs a jump to a session and the clean pass after c
//! and y.

mod away;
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
mod pull_requests;
pub(crate) mod queue;
mod seen;
mod sessions;
mod since;
mod snapshot;
mod terminal;
mod view;

use std::fs;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use crate::commands::{Outcome, clean};
use crate::external::cards::{CardCli, CardKey, CardNote, Cards};
use crate::shared::run_folder::RunFolder;
use crate::shared::{HubError, OwnedTools, Tools};
use listen::StepListener;
use queue::{BoardReading, read_board_reading};
use seen::Visits;
use terminal::Screen;
use view::{Board, Step};

pub use board_json::print_board_json;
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
    let cards = tools.cards.clone();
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
        while let Ok((key, note)) = notes.try_recv() {
            board.show_card_note(&key, note);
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
            if !follow_step(step, &mut board, &jobs, &cards, &note_sender) {
                break;
            }
            changed = true;
        }
        if let Some((_, steps)) = &listener {
            for sent in steps.try_iter() {
                let (going, reply) =
                    control::answer_sent_step(&mut board, &sent.text, |board, step| {
                        let going = follow_step(step, board, &jobs, &cards, &note_sender);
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
    cards: &CardCli,
    notes: &Sender<(CardKey, Result<CardNote, String>)>,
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
        Step::ReadCard(key) => read_card_aside(cards, key, notes),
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
    }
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
        Some((run, other_runs)) => clean::run_clean_listed(tools, run, other_runs, names, &now),
        None => Err(HubError::NotDone("no hub running".to_owned())),
    });
    cleaned.map_or_else(
        |error| vec![format!("clean failed: {error}")],
        |outcome| outcome.lines,
    )
}

/// Reads one card's note on a new thread and sends it with its key.
/// Like the reading thread, it is never joined, so q quits at once.
fn read_card_aside(
    cards: &CardCli,
    key: CardKey,
    notes: &Sender<(CardKey, Result<CardNote, String>)>,
) {
    let cards = cards.clone();
    let notes = notes.clone();
    thread::spawn(move || {
        let note = cards.read_card(&key).map_err(|error| error.to_string());
        // A send fails only after the board has quit.
        let _ = notes.send((key, note));
    });
}

/// Wraps a terminal read or write failure for `main` to print.
fn wrap_terminal_error(source: io::Error) -> HubError {
    HubError::File {
        path: PathBuf::from("the terminal"),
        source,
    }
}
