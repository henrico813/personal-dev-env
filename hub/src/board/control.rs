//! Shows the board to an agent as JSON. It does the work of
//! `hub board --dump` and `hub board --control`. `--control` reads one
//! step per line, such as `tap card:DEMO-KB-007` or `press esc`, and
//! prints the screen after each, so an agent can tap what the user taps
//! without a phone. Tests use it, and an agent drives the board the
//! user watches through `answer_sent_step`. Read `control_board` first.

use std::io::{self, BufRead, ErrorKind, Write};
use std::path::PathBuf;
use std::time::Instant;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::elements::ScreenDump;
use super::queue::{Hubs, read_board_reading};
use super::seen::Visits;
use super::view::{Board, Step};
use super::{ScreenSize, read_card_and_timeline};
use crate::shared::Outcome;
use crate::shared::{HubError, Tools};

/// What the clean output page shows under `--control`.
const CONTROL_CLEAN: &str = "the clean pass runs only on the live board";

/// What a todo card's page shows after s under `--control`.
const CONTROL_START: &str = "a start runs only on the live board";

/// Reads the hubs' state once and returns the board's first screen,
/// `size` large, as one JSON line.
///
/// # Errors
///
/// `HubError::Herdr` when Herdr cannot list the agents, and
/// `HubError::File` when a run folder file cannot be read.
pub fn dump_board(
    tools: &Tools<'_>,
    hubs: &Hubs,
    time_zone: &TimeZone,
    size: ScreenSize,
) -> Result<Outcome, HubError> {
    let mut board = make_read_only_board(tools, time_zone);
    board.show_reading(Ok(read_board_reading(tools, hubs, time_zone)?));
    let dump = board.dump(size.columns, size.rows, None);
    Ok(Outcome {
        lines: vec![to_json(&dump)?],
    })
}

/// Writes the board's first screen to `output` as one JSON line, then
/// one more after each step in `input`, once any read the step starts
/// ends. It stops at the end of `input`, after a step that quits, or
/// when the reader of `output` closes it.
///
/// # Errors
///
/// `HubError::Usage` for a step it cannot follow, such as a tap on an
/// id the screen does not show. The error names the step's line, and
/// the screens before it are already written. `HubError::Herdr` and
/// `HubError::File` as `dump_board` gives them, and `HubError::File`
/// when `input` or `output` fails.
pub fn control_board(
    tools: &Tools<'_>,
    hubs: &Hubs,
    time_zone: &TimeZone,
    size: ScreenSize,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<Outcome, HubError> {
    let done = Outcome { lines: Vec::new() };
    let mut board = make_read_only_board(tools, time_zone);
    board.show_reading(Ok(read_board_reading(tools, hubs, time_zone)?));
    if !write_dump(output, &board.dump(size.columns, size.rows, None))? {
        return Ok(done);
    }
    for (number, line) in input.lines().enumerate() {
        let line = line.map_err(|source| HubError::File {
            path: PathBuf::from("standard input"),
            source,
        })?;
        let step = line.trim();
        if step.is_empty() {
            continue;
        }
        let event = parse_step(step, &board)
            .map_err(|reason| HubError::Usage(format!("line {}: {reason}", number + 1)))?;
        let dump = match board.handle_input(&event) {
            Step::Quit => make_quit_dump(step),
            Step::Refresh => {
                let reading =
                    read_board_reading(tools, hubs, time_zone).map_err(|error| error.to_string());
                board.show_reading(reading);
                board.dump(size.columns, size.rows, Some(step.to_owned()))
            }
            Step::ReadCard(key) => {
                let now = Timestamp::now().to_zoned(time_zone.clone());
                let read = read_card_and_timeline(tools.cards, &key, tools.runs_folder, &now);
                board.show_card_reading(&key, read);
                board.dump(size.columns, size.rows, Some(step.to_owned()))
            }
            // `--control` never moves the user's screen, so a jump only
            // prints the board as it is.
            Step::Jump(_) | Step::Stay => {
                board.dump(size.columns, size.rows, Some(step.to_owned()))
            }
            // Nor does it close sessions, so y shows why nothing closed.
            Step::Clean { .. } => {
                board.show_clean_output(vec![CONTROL_CLEAN.to_owned()]);
                board.dump(size.columns, size.rows, Some(step.to_owned()))
            }
            // Nor does it read a model or start a card, so s shows why
            // on the card's page.
            Step::PreviewStart { key, .. } | Step::StartCard { key, .. } => {
                board.show_start_preview(&key, Err(CONTROL_START.to_owned()), Instant::now());
                board.dump(size.columns, size.rows, Some(step.to_owned()))
            }
        };
        if !write_dump(output, &dump)? || dump.page == "quit" {
            break;
        }
    }
    Ok(done)
}

/// Returns a board with no colors whose SINCE YOU LEFT starts at the
/// time the live board saved, for screens that never save it.
pub(super) fn make_read_only_board(tools: &Tools<'_>, time_zone: &TimeZone) -> Board {
    let mut board = Board::new(false);
    let visits = Visits::start(tools.state_folder, Timestamp::now());
    board.show_visit(visits.since(), visits.measure_time_away(), time_zone);
    board
}

/// Follows an agent's step as the user's own tap or key, and returns
/// whether the board goes on, with the reply line, which holds `error`
/// when the board refuses the step. `follow` does the rest of the step,
/// such as a read, then draws the screen and returns false on a quit.
///
/// # Errors
///
/// Any error `follow` returns, and `HubError::File` when the screen
/// cannot be written as JSON.
pub(super) fn answer_sent_step(
    board: &mut Board,
    step: &str,
    follow: impl FnOnce(&mut Board, Step) -> Result<bool, HubError>,
) -> Result<(bool, String), HubError> {
    let event = match parse_step(step, board) {
        Ok(event) => event,
        Err(reason) => {
            let reply = serde_json::json!({ "step": step, "error": reason });
            return Ok((true, reply.to_string()));
        }
    };
    let next = board.handle_input(&event);
    let going = follow(board, next)?;
    let dump = if going {
        board.dump_drawn(Some(step.to_owned()))
    } else {
        make_quit_dump(step)
    };
    Ok((going, to_json(&dump)?))
}

/// Turns one step, such as `tap card:DEMO-KB-007` or `press esc`, into
/// the input it stands for. `tap ID` taps the first column of that
/// element, and refuses a hidden one with the step that shows it.
fn parse_step(step: &str, board: &Board) -> Result<Event, String> {
    let (verb, rest) = step.split_once(' ').unwrap_or((step, ""));
    let rest = rest.trim();
    let make_mouse_event = |kind, column, row| {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    match verb {
        "tap" => {
            let tap = MouseEventKind::Down(MouseButton::Left);
            if let Some((column, row)) = parse_place(rest) {
                return Ok(make_mouse_event(tap, column, row));
            }
            let elements = board.collect_elements();
            let element = elements
                .iter()
                .find(|element| element.id == rest)
                .ok_or_else(|| format!("the screen shows no {rest}"))?;
            match (element.place, &element.hiding) {
                (Some(place), _) => Ok(make_mouse_event(tap, place.column, place.row)),
                (None, Some(hiding)) => Err(format!(
                    "{rest} is hidden by {}; send {} first",
                    hiding.hidden_by.word(),
                    hiding.show
                )),
                (None, None) => Err(format!("the screen shows no {rest}")),
            }
        }
        "press" => parse_key(rest)
            .map(Event::Key)
            .ok_or_else(|| format!("{rest} is not a key such as q, tab, esc or ctrl-c")),
        "wheel" => match rest {
            "up" => Ok(make_mouse_event(MouseEventKind::ScrollUp, 0, 0)),
            "down" => Ok(make_mouse_event(MouseEventKind::ScrollDown, 0, 0)),
            _ => Err(format!("wheel takes up or down, not {rest}")),
        },
        _ => Err(format!("{step} is not a tap, press or wheel step")),
    }
}

/// Reads `COLUMN ROW`, such as `0 5`.
fn parse_place(text: &str) -> Option<(u16, u16)> {
    let (column, row) = text.split_once(' ')?;
    Some((column.parse().ok()?, row.trim().parse().ok()?))
}

/// Reads a key name, such as `enter`, `tab`, `pagedown` or one
/// character.
fn parse_key(name: &str) -> Option<KeyEvent> {
    let code = match name {
        "ctrl-c" => return Some(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        "enter" => KeyCode::Enter,
        "esc" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "space" => KeyCode::Char(' '),
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        _ => {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(only), None) => KeyCode::Char(only),
                _ => return None,
            }
        }
    };
    Some(KeyEvent::new(code, KeyModifiers::NONE))
}

/// Returns the screen after `step` quit the board.
fn make_quit_dump(step: &str) -> ScreenDump {
    ScreenDump {
        step: Some(step.to_owned()),
        page: "quit",
        elements: Vec::new(),
        lines: Vec::new(),
    }
}

/// Writes `dump` as one line and returns false when the reader closed
/// `output` early, as `head` does.
fn write_dump(output: &mut dyn Write, dump: &ScreenDump) -> Result<bool, HubError> {
    let written = writeln!(output, "{}", to_json(dump)?).and_then(|()| output.flush());
    match written {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(false),
        Err(source) => Err(wrap_output_error(source)),
    }
}

/// Returns `dump` as one line of JSON.
fn to_json(dump: &ScreenDump) -> Result<String, HubError> {
    serde_json::to_string(dump).map_err(|error| wrap_output_error(io::Error::from(error)))
}

/// Wraps a failure to write standard output for `main` to print.
pub(super) fn wrap_output_error(source: io::Error) -> HubError {
    HubError::File {
        path: PathBuf::from("standard output"),
        source,
    }
}
