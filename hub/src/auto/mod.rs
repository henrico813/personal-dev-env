//! Works approved cards without the user, in auto runs.
//!
//! Runs the steps of an auto run, in `AutoStep` order. They write the
//! cards ready to start to `todo.md`, check `run.md`, ask the user to
//! approve it, and write the run's status brief. An auto run works a
//! list of cards the user approved, without the user, until each card
//! stops at a pull request or a question. That list, `run.md`, names
//! every card ready to start once, and may name cards in progress or
//! needing the user's review that the user picked. Only the cards
//! under `## Run` are worked.
//!
//! An ask is one approval request that `hub auto approve` files for
//! `run.md`. The event log of the hub that asked records it, so that hub's
//! `hub next` can name a later yes.
//!
//! ```text
//! # Auto run 2
//!
//! Run tier: T1
//!
//! ## Run
//! - DEMO-KB-007 demo: retry failed uploads
//!
//! ## Needs your hands
//! - DEMO-KB-009 demo: plug in the new disk
//! ```

pub(crate) mod approval_adapter;
pub(crate) mod stall;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use jiff::Zoned;
use regex::Regex;

use self::approval_adapter::{AUTO_RUN_TOOL, RunRequest, START_ACTION};
use crate::decisions::adapters::find_request_id;
use crate::decisions::questions::read_open_questions;
use crate::external::cards::{CardKey, CardNote, KEY_PATTERN, ListedCard, Stage};
use crate::layout::sidebar;
use crate::shared::Outcome;
use crate::shared::events::{self, Event, EventKind};
use crate::shared::run_folder::{self, APPROVED_FILE, RunFolder};
use crate::shared::run_folder_search::{RUN_PREFIX, resolve_run_folder_in};
use crate::shared::{HubError, Tools};
use crate::watch;

/// The title line of `run.md`, such as `# Auto run 2`.
static RUN_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^# Auto run ([0-9]+)$").unwrap());
/// A card line of `run.md`, such as `- DEMO-KB-007 demo: retry`.
static LISTED_CARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"^- ({KEY_PATTERN})\b")).unwrap());

/// Holds the request of an ask until hub has read its last answer. A rerun
/// hands the same bytes to `request`, which finds the saved request by them.
const REQUEST_FILE: &str = "approval-request.json";

/// Says what an ask that left the run not approved means for the hub.
/// Each line for such an ask holds it.
const NOTHING_STARTS: &str = "the run is not approved and nothing may start";

/// The tiers a run may have. A run's tier sets which of its plans wait for
/// the user before they are built, as the `auto-run` skill says.
const RUN_TIERS: [&str; 3] = ["T1", "T2", "T3"];

/// What an exit code of pdev's `request` says of an ask. The Exit Codes
/// table of `pdev/docs/reference/request-command.md` lists the codes.
#[derive(Clone, Copy)]
enum RequestExit {
    /// Exit 0. The run step ran, so it wrote `approved.md`.
    RunStepDone,
    /// Exit 2. The request was refused, and the user was not asked.
    Refused,
    /// Exit 3. The user has not answered yet.
    NoAnswerYet,
    /// Exit 4. The user said no.
    Declined,
    /// Exit 5. The user said yes, but the run step failed and wrote nothing.
    RunStepFailed,
    /// Exit 6. The run step was cut off after the user's yes.
    RunStepCutOff,
    /// Exit 1, or a code `request` never gives. pdev or the adapter failed,
    /// and the code names no answer.
    Failed(i32),
    /// No exit code, since a signal stopped `request`.
    Stopped,
}

impl RequestExit {
    /// Reads the exit code of `request`, which is `None` after a signal.
    fn from_code(code: Option<i32>) -> Self {
        match code {
            Some(0) => Self::RunStepDone,
            Some(2) => Self::Refused,
            Some(3) => Self::NoAnswerYet,
            Some(4) => Self::Declined,
            Some(5) => Self::RunStepFailed,
            Some(6) => Self::RunStepCutOff,
            Some(other) => Self::Failed(other),
            None => Self::Stopped,
        }
    }

    /// Tells whether `request` gave the last answer of its ask, so the next
    /// ask is a new request. While the user has not answered, or the
    /// program named no answer, a rerun must read the same request.
    fn is_ask_over(self) -> bool {
        match self {
            Self::RunStepDone
            | Self::Refused
            | Self::Declined
            | Self::RunStepFailed
            | Self::RunStepCutOff => true,
            Self::NoAnswerYet | Self::Failed(_) | Self::Stopped => false,
        }
    }

    /// Returns the code hub exits with when the ask left no `approved.md`.
    /// It is the code of `request` where that names an answer, and 1 for a
    /// failed program.
    fn to_hub_code(self) -> u8 {
        match self {
            Self::Refused => 2,
            Self::NoAnswerYet => 3,
            Self::Declined => 4,
            Self::RunStepFailed => 5,
            Self::RunStepCutOff => 6,
            Self::RunStepDone | Self::Failed(_) | Self::Stopped => 1,
        }
    }
}

/// `run.md` read into its number and the keys under each heading.
#[derive(Default)]
pub(crate) struct RunList {
    /// From the `# Auto run N` line.
    pub(crate) number: Option<u32>,
    sections: BTreeMap<String, Vec<CardKey>>,
}

impl RunList {
    /// Returns the keys under `## Run`, the cards the run works.
    pub(crate) fn run_keys(&self) -> &[CardKey] {
        self.sections.get("Run").map_or(&[], Vec::as_slice)
    }
}

/// Writes the title, project and criteria of every card ready to
/// start to `todo.md`, and prints it.
///
/// # Errors
///
/// `HubError::Card` when a `Cards` call fails, before `todo.md`
/// changes.
pub fn run_auto_todo(tools: &Tools<'_>, run: &RunFolder) -> Result<Outcome, HubError> {
    let mut descriptions = Vec::new();
    for key in tools.cards.list_todo()? {
        let note = tools.cards.read_card(&key)?;
        descriptions.push(describe_card(&key, &note));
    }
    let text = if descriptions.is_empty() {
        format!("No {} cards.\n", Stage::Todo.as_str())
    } else {
        descriptions.join("\n\n") + "\n"
    };
    run_folder::write_file_whole(&run.path().join("todo.md"), &text)?;
    Ok(Outcome {
        lines: text.lines().map(str::to_owned).collect(),
    })
}

/// Checks `run.md` against the cards' stages, and prints how many cards
/// the run works.
///
/// # Errors
///
/// `HubError::NotDone` with one line per problem.
pub fn run_auto_check(tools: &Tools<'_>, run: &RunFolder) -> Result<Outcome, HubError> {
    let Some(text) = run.read_file_if_exists("run.md")? else {
        return Err(HubError::NotDone("run.md does not exist".to_owned()));
    };
    let number = check_run_text(&tools.cards.list_cards()?, &text)
        .map_err(|problems| HubError::NotDone(problems.join("\n")))?;
    Ok(Outcome::from_line(format!(
        "run {number}: {} cards to run",
        read_run_list(&text).run_keys().len()
    )))
}

/// Asks the user to approve `run.md` and prints the answer. `program` is
/// pdev's `request`, which shows the user the run's cards and tier and
/// starts `hub approval run` after a yes. Only that step writes
/// `approved.md`, so no reply in chat approves a run.
///
/// Two run folders take part. `auto_run` is the auto run's folder, which
/// holds `run.md` and gets `approved.md`. `hub_run` is the asking hub's own
/// run folder. Its event log gets the ask before the user is asked, so the
/// ask outlasts a stopped command. When the yes comes after this command
/// ended, that hub's `run_next` prints a line.
///
/// Until an ask's last answer is read, a rerun for the same `run.md` reads
/// that answer and asks nothing new. An edited `run.md` and a rerun after
/// a no are new asks.
///
/// # Errors
///
/// `HubError::Usage` when the user was asked nothing for one of these
/// reasons. `hub_run` is no hub's run folder, or is the auto run's folder.
/// `run.md` is missing or fails its check. `approved.md` holds another list
/// than `run.md`.
///
/// `HubError::Card` or `HubError::File` when the board cannot be read or the
/// ask cannot be recorded, also before the user is asked.
///
/// `HubError::Exited` when the ask left no `approved.md`. It holds what the
/// hub does next, and its code is `RequestExit::to_hub_code`.
pub fn run_auto_approve(
    tools: &Tools<'_>,
    auto_run: &RunFolder,
    hub_run: &RunFolder,
    program: &Path,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    check_asking_hub_folder(auto_run, hub_run, tools.runs_folder)?;
    let failed_check = || HubError::Usage("run.md fails its check; run hub auto check".to_owned());
    let run_md = auto_run
        .read_file_if_exists("run.md")?
        .ok_or_else(failed_check)?;
    if auto_run.is_approved_auto_run()? {
        // The yes came after an earlier run of this command stopped waiting.
        forget_ask(auto_run, hub_run, now);
        return read_approval(auto_run, &run_md);
    }
    let request_path = auto_run.path().join(REQUEST_FILE);
    if !is_waiting_request(auto_run, &run_md)? {
        // The board is read only for a new ask, since `card list` is slow.
        check_run_text(&tools.cards.list_cards()?, &run_md).map_err(|_| failed_check())?;
        let request = RunRequest {
            run_md: run_md.clone(),
            asked: Some(now.timestamp().to_string()),
        };
        let request_text = serde_json::to_string(&request).expect("text always serializes");
        run_folder::write_file_whole(&request_path, &request_text)?;
    }
    // An agent's tool can stop this command before the wait ends, so the
    // ask goes into the log before `request` runs.
    record_ask(auto_run, hub_run, now)?;
    // `request` takes the folder it runs in as the folder of the request.
    // `hub approval` accepts only a `herdr-hub.*` run folder whose `run.md`
    // holds the request's text.
    let output = Command::new(program)
        .args([AUTO_RUN_TOOL, START_ACTION])
        .arg(&request_path)
        .current_dir(auto_run.path())
        .output()
        .map_err(|source| HubError::Exited {
            code: 1,
            next_step: format!(
                "the approval program cannot start ({}), so the user was not asked. Ask \
                 the user to run pde-installer install. Then run this same command again.",
                source.kind()
            ),
        })?;
    let exit = RequestExit::from_code(output.status.code());
    // Only `hub approval run` writes `approved.md`, so the file is the yes.
    let is_approved = auto_run.is_approved_auto_run()?;
    let is_ask_over = exit.is_ask_over();
    if is_approved || is_ask_over {
        forget_ask(auto_run, hub_run, now);
    }
    if is_approved {
        return read_approval(auto_run, &run_md);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // A failed lock check counts as watched, so the line never tells the
    // hub to start a second `hub next`.
    let is_unwatched = matches!(hub_run.is_watcher_running(), Ok(false));
    let next_step =
        describe_unapproved_run(exit, stdout.trim(), &stderr, hub_run.path(), is_unwatched);
    Err(HubError::Exited {
        code: exit.to_hub_code(),
        next_step,
    })
}

/// Checks that the event log of `hub_run` is one a `hub next` reads. The
/// folder must be a hub's run folder, a `herdr-hub.*` folder right in
/// `runs_folder`, and not the auto run's own folder. Every link is resolved
/// first, so a link to the auto run's folder is refused too.
fn check_asking_hub_folder(
    auto_run: &RunFolder,
    hub_run: &RunFolder,
    runs_folder: &Path,
) -> Result<(), HubError> {
    let hub_folder = resolve_run_folder_in(hub_run.path(), runs_folder).ok_or_else(|| {
        HubError::Usage(format!(
            "--hub-run {} is no hub's run folder; pass your own run folder, a {RUN_PREFIX}* \
             folder in {}",
            hub_run.path().display(),
            runs_folder.display()
        ))
    })?;
    let auto_folder =
        fs::canonicalize(auto_run.path()).unwrap_or_else(|_| auto_run.path().to_owned());
    if hub_folder == auto_folder {
        return Err(HubError::Usage(
            "--hub-run names the auto run's folder; pass your own run folder, the one \
             your hub next watches"
                .to_owned(),
        ));
    }
    Ok(())
}

/// Checks the whole text of `run.md`, its shape as `check_run_shape` does
/// and its cards as `check_run_list` does. Returns the run's number, or
/// every problem.
fn check_run_text(cards: &[ListedCard], text: &str) -> Result<u32, Vec<String>> {
    let shape = check_run_shape(text);
    let mut problems = shape.as_ref().err().cloned().unwrap_or_default();
    problems.extend(check_run_list(cards, &read_run_list(text)));
    match shape {
        Ok((number, _)) if problems.is_empty() => Ok(number),
        _ => Err(problems),
    }
}

/// Checks what `run.md` needs before a card can show it, which reads no
/// board. Returns the run's number and tier, or every problem.
pub(crate) fn check_run_shape(text: &str) -> Result<(u32, &'static str), Vec<String>> {
    let list = read_run_list(text);
    let tier = find_run_tier(text);
    let mut problems = Vec::new();
    if list.number.is_none() {
        problems.push("run.md lacks its '# Auto run N' title".to_owned());
    }
    if tier.is_none() {
        problems.push(
            "run.md lacks its run tier; write a line such as 'Run tier: T1' under the \
             title, with T1, T2 or T3"
                .to_owned(),
        );
    }
    if list.run_keys().is_empty() {
        problems.push("run.md lists no card under '## Run'".to_owned());
    }
    match (list.number, tier) {
        (Some(number), Some(tier)) if problems.is_empty() => Ok((number, tier)),
        _ => Err(problems),
    }
}

/// Returns the line for the run that `approved.md` approves.
///
/// # Errors
///
/// `HubError::Usage` when `approved.md` does not end with `run_md`, the
/// text of `run.md` now. The user approved another list then, and a hub
/// that read exit 0 would start the run with a list the user never saw.
fn read_approval(auto_run: &RunFolder, run_md: &str) -> Result<Outcome, HubError> {
    let approved = auto_run.read_optional_file(APPROVED_FILE)?;
    if !approved.ends_with(run_md) {
        return Err(HubError::Usage(
            "approved.md holds another list than run.md, so run.md is not approved. \
             Start the run from approved.md as the user approved it, or make a new run \
             folder for the list in run.md."
                .to_owned(),
        ));
    }
    Ok(Outcome::from_line(describe_approved_run(&read_run_list(
        &approved,
    ))))
}

/// Tells whether `REQUEST_FILE` holds an ask about this text of `run.md`
/// whose last answer hub has not read.
fn is_waiting_request(auto_run: &RunFolder, run_md: &str) -> Result<bool, HubError> {
    let Some(saved) = auto_run.read_file_if_exists(REQUEST_FILE)? else {
        return Ok(false);
    };
    let request: Option<RunRequest> = serde_json::from_str(&saved).ok();
    Ok(request.is_some_and(|request| request.run_md == run_md))
}

/// Writes the ask to the event log of `hub_run`, unless the log holds it.
/// From then on that hub's `run_next` looks for the run's `approved.md`.
/// A failure stops the command before the user is asked, since a yes
/// would then wake no hub.
fn record_ask(auto_run: &RunFolder, hub_run: &RunFolder, now: &Zoned) -> Result<(), HubError> {
    let folder = auto_run.path().to_owned();
    if events::load_memory(hub_run)?.asked_runs.contains(&folder) {
        return Ok(());
    }
    let asked = Event {
        at: now.timestamp(),
        kind: EventKind::AutoRunAsked { folder },
    };
    events::append_event(hub_run, &asked)
}

/// Ends an ask whose last answer was read. It deletes the request file and
/// appends an answer-read event to the log of `hub_run`. That hub's
/// `run_next` then prints no line for an answer the hub already has.
///
/// It reports no failure, since the answer matters more. An ask left open
/// in the log only makes `run_next` name a run whose answer the hub has.
fn forget_ask(auto_run: &RunFolder, hub_run: &RunFolder, now: &Zoned) {
    // The folder holds no request file when the yes was found at the start.
    let _ = fs::remove_file(auto_run.path().join(REQUEST_FILE));
    let folder = auto_run.path().to_owned();
    let is_recorded =
        events::load_memory(hub_run).is_ok_and(|memory| memory.asked_runs.contains(&folder));
    if !is_recorded {
        return;
    }
    let read = Event {
        at: now.timestamp(),
        kind: EventKind::AutoRunAnswerRead { folder },
    };
    let _ = events::append_event(hub_run, &read);
}

/// Returns the line hub prints for an ask that left no `approved.md`,
/// which says what the hub does next. `stdout` is the reason
/// `hub approval run` gave, and `stderr` what `request` said of the ask.
/// `hub_run` and `is_unwatched` are those of `describe_unanswered_ask`.
fn describe_unapproved_run(
    exit: RequestExit,
    stdout: &str,
    stderr: &str,
    hub_run: &Path,
    is_unwatched: bool,
) -> String {
    // `request` starts each of its lines with its name.
    let said: Vec<&str> = stderr
        .lines()
        .map(|line| line.strip_prefix("request: ").unwrap_or(line).trim())
        .filter(|line| !line.is_empty())
        .collect();
    let all_said = said.join(" ");
    // `request` fails with a line that starts with `cannot run approved`
    // when it could not start the run step after a yes.
    let could_not_start_run_step = said
        .iter()
        .any(|line| line.starts_with("cannot run approved"));
    match exit {
        RequestExit::Refused => {
            let reason = all_said
                .rsplit_once("refused: ")
                .map_or(all_said.as_str(), |(_, reason)| reason);
            format!("the user was not asked, since {reason}")
        }
        RequestExit::NoAnswerYet => describe_unanswered_ask(&said, hub_run, is_unwatched),
        RequestExit::Declined => format!(
            "the user said no, so {NOTHING_STARTS}. Ask the user what to change in \
             run.md. This command asks the user again when you run it again."
        ),
        RequestExit::RunStepFailed => format!(
            "the user said yes, but approved.md was not written, so {NOTHING_STARTS}. \
             {stdout}"
        ),
        RequestExit::RunStepCutOff => format!(
            "the write of approved.md was cut off, so {NOTHING_STARTS}. Run this \
             command again, which asks the user again."
        ),
        // The run step writes `approved.md` before `request` exits 0, so
        // only another program at the path exits 0 without the file.
        RequestExit::RunStepDone => format!(
            "the approval program ended with no approved.md written, so \
             {NOTHING_STARTS}. Ask the user to run pde-installer install. Then run this \
             same command again."
        ),
        RequestExit::Failed(_) if could_not_start_run_step => format!(
            "the user said yes, but the write of approved.md could not start, so \
             {NOTHING_STARTS}. Run this same command again. The approval program \
             said: {all_said}"
        ),
        // Any other code names no answer, so it comes out as a failed program.
        RequestExit::Failed(code) => format!(
            "the approval program failed with exit {code}, so nothing says that the \
             user was asked. Ask the user to run pde-installer install. Then run this \
             same command again. The approval program said: {all_said}"
        ),
        RequestExit::Stopped => {
            "the approval program was stopped before it answered, so hub cannot tell \
             whether the user was asked. Run this same command again to read the answer."
                .to_owned()
        }
    }
}

/// Says what the hub does while the user has not answered, from `said`,
/// the lines of `request`. Hub cannot tell whether a popup or a phone
/// question reached the user. So the line gives the command the user
/// answers with in a terminal, and a failed phone question as `request`
/// worded it.
///
/// Only the `hub next` on `hub_run`, the asking hub's run folder, prints a
/// later yes. The line names that folder, so a hub that passed another
/// hub's folder can tell. When `is_unwatched`, no `hub next` runs there,
/// and the line says to start one.
fn describe_unanswered_ask(said: &[&str], hub_run: &Path, is_unwatched: bool) -> String {
    let hub_run = hub_run.display();
    let no_answer = format!("the user has not answered yet, so {NOTHING_STARTS}.");
    let start_hub_next = is_unwatched.then(|| {
        format!(
            "No hub next watches {hub_run}, so first start hub next --run {hub_run} in the \
             background."
        )
    });
    let wait_for_yes = format!(
        "End your turn. The hub next on {hub_run} prints a line that starts 'auto run \
         approved in' once the user says yes. Run this same command again then, or when \
         the user says they answered. If that folder is not your own run folder, run \
         this command again now with your own as --hub-run."
    );
    let request_id = said.iter().find_map(|line| find_request_id(line));
    let answer_in_terminal = match request_id {
        Some(id) => format!(
            "If no popup or phone question reached the user, tell them to answer in a \
             terminal with pde-pr-approve {id}. Never run that command yourself, since \
             only the user answers."
        ),
        None => "If no popup or phone question reached the user, tell them that the start \
                 of the auto run waits for an answer."
            .to_owned(),
    };
    let phone_failure = said
        .iter()
        .find(|line| line.starts_with("the phone question failed"))
        .map(|failure| format!("The approval program said: {failure}."));
    let sentences = [
        Some(no_answer),
        start_hub_next,
        Some(wait_for_yes),
        Some(answer_in_terminal),
        phone_failure,
    ];
    sentences
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Writes `brief-now.md`, one line per card of the run, and prints it.
/// A card's line is the first non-empty line of its worker's status
/// file. It says `(needs you)` while the card holds an open question.
/// A `Questions for you: N` line follows, then one line per open
/// question of the run's cards, such as
/// `- DEMO-KB-002 Q1, asked 2026-11-25 Deploy tonight?`. Last come
/// `STALLED since ...` lines while the run has
/// stalled, or `Run ended` lines, as `stall::describe_stall_or_end`
/// says; a failed stall check adds a warning line to the output only.
/// It then puts the hubs at the top of the sidebar, and a
/// failure there adds a warning line to the output, never to the file.
///
/// # Errors
///
/// `HubError::NotDone` when the run has no `approved.md`, so a run the
/// user never approved starts nothing. `HubError::Card` when the open
/// questions cannot be read.
pub fn run_auto_now(tools: &Tools<'_>, run: &RunFolder, now: &Zoned) -> Result<Outcome, HubError> {
    let Some(approved) = run.read_file_if_exists(APPROVED_FILE)? else {
        return Err(HubError::NotDone(
            "the run is not approved; start nothing".to_owned(),
        ));
    };
    let list = read_run_list(&approved);
    let mut questions = read_open_questions(tools.cards)?;
    questions.retain(|question| list.run_keys().contains(&question.key));
    let mut lines = vec![match list.number {
        Some(number) => format!("Auto run {number}"),
        None => "Auto run".to_owned(),
    }];
    for key in list.run_keys() {
        let status_file = format!("status-{}-auto.md", key.as_str().to_lowercase());
        let status = run.read_optional_file(&status_file)?;
        let news = status
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("not started");
        let mark = if questions.iter().any(|question| question.key == *key) {
            " (needs you)"
        } else {
            ""
        };
        lines.push(format!("{}{mark}: {news}", key.as_str()));
    }
    lines.push(format!("Questions for you: {}", questions.len()));
    lines.extend(
        questions
            .iter()
            .map(|question| format!("- {} {}", question.format_label(), question.title)),
    );
    let stall = stall::describe_stall_or_end(
        tools,
        run,
        &approved,
        list.number,
        list.run_keys(),
        &questions,
        now,
    );
    let mut warnings = Vec::new();
    match stall {
        Ok(state) => lines.extend(state),
        Err(error) => warnings.push(format!("could not check for a stall: {error}")),
    }
    let text = lines.join("\n") + "\n";
    run_folder::write_file_whole(&run.path().join("brief-now.md"), &text)?;
    lines.extend(warnings);
    if let Some(warning) = sidebar::gather_after_hub_start(tools) {
        lines.push(warning);
    }
    Ok(Outcome { lines })
}

/// Returns every problem of the cards in `run.md` against the board. A
/// listed card must be ready to start, in progress or needing the
/// user's review, and listed only once. Every card ready to start must
/// be listed, so the briefing accounts for each one.
fn check_run_list(cards: &[ListedCard], list: &RunList) -> Vec<String> {
    let listed: Vec<&CardKey> = list.sections.values().flatten().collect();
    let mut problems = Vec::new();
    for key in listed.iter().copied().collect::<BTreeSet<_>>() {
        if listed.iter().filter(|other| **other == key).count() > 1 {
            problems.push(format!("{} is listed more than once", key.as_str()));
        }
        match cards.iter().find(|card| card.key == *key) {
            None => problems.push(format!("{} is not on the board", key.as_str())),
            Some(card) if matches!(card.stage, Stage::Todo | Stage::Active | Stage::InReview) => {}
            Some(card) => problems.push(format!(
                "{} is a {} card; a run takes {}, {} or {} cards",
                key.as_str(),
                card.stage.as_str(),
                Stage::Todo.as_str(),
                Stage::Active.as_str(),
                Stage::InReview.as_str()
            )),
        }
    }
    for key in cards
        .iter()
        .filter(|card| card.stage == Stage::Todo)
        .map(|card| &card.key)
    {
        if !listed.contains(&key) {
            problems.push(format!(
                "{} card {} is missing from run.md",
                Stage::Todo.as_str(),
                key.as_str()
            ));
        }
    }
    problems
}

/// Reads `run.md` or `approved.md` into a `RunList`. A card line
/// before the first `## ` heading belongs to no heading and is left
/// out.
pub(crate) fn read_run_list(text: &str) -> RunList {
    let mut list = RunList::default();
    let mut heading: Option<&str> = None;
    for line in text.lines() {
        if let Some(title) = RUN_TITLE.captures(line) {
            list.number = title[1].parse().ok();
        } else if let Some(name) = line.strip_prefix("## ") {
            let name = name.trim();
            list.sections.entry(name.to_owned()).or_default();
            heading = Some(name);
        } else if let Some(name) = heading
            && let Some(card) = LISTED_CARD.captures(line)
            && let Ok(key) = card[1].parse()
            && let Some(keys) = list.sections.get_mut(name)
        {
            keys.push(key);
        }
    }
    list
}

/// Returns each card line under `## Run` without its `- `, such as
/// `DEMO-KB-007 demo: retry`. The approval card shows one row for each.
pub(crate) fn list_run_card_lines(text: &str) -> Vec<&str> {
    let mut is_under_run = false;
    let mut card_lines = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("## ") {
            is_under_run = name.trim() == "Run";
            continue;
        }
        let is_card_line = LISTED_CARD.is_match(line);
        if is_under_run && is_card_line {
            card_lines.push(line.trim_start_matches("- "));
        }
    }
    card_lines
}

/// Returns the tier on the `Run tier:` line of `run.md`, or `None` when the
/// line is missing or names no tier of `RUN_TIERS`.
fn find_run_tier(text: &str) -> Option<&'static str> {
    let written = text
        .lines()
        .find_map(|line| line.strip_prefix("Run tier:"))?
        .trim();
    RUN_TIERS.into_iter().find(|tier| *tier == written)
}

/// Returns the line that says a run is approved, such as
/// `approved run 2: 3 cards`, for the list in its `approved.md`.
pub(crate) fn describe_approved_run(list: &RunList) -> String {
    let count = list.run_keys().len();
    match list.number {
        Some(number) => format!("approved run {number}: {count} cards"),
        None => format!("approved run: {count} cards"),
    }
}

/// Tells whether `key` stands under `## Run` in the `approved.md` of a
/// run whose hub Herdr lists now. A live run with no `approved.md`,
/// such as a kanban hub's, lists no card. A run whose event log cannot
/// be read counts as not live.
///
/// # Errors
///
/// `HubError::Herdr` when Herdr cannot list the agents.
/// `HubError::File` when the runs folder or an `approved.md` cannot be
/// read.
pub(crate) fn is_on_live_run(tools: &Tools<'_>, key: &CardKey) -> Result<bool, HubError> {
    let agents = tools.herdr.list_agents()?;
    for run in watch::find_hub_runs(tools.runs_folder, &agents)?.live {
        let Some(approved) = run.read_file_if_exists(APPROVED_FILE)? else {
            continue;
        };
        if read_run_list(&approved).run_keys().contains(key) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Writes a card's heading, project and criteria for the AI model that
/// sorts the cards. A card with no project shows `-`.
fn describe_card(key: &CardKey, note: &CardNote) -> String {
    let project = if note.project.is_empty() {
        "-"
    } else {
        note.project.as_str()
    };
    let heading = format!("## {} {}", key.as_str(), note.title);
    let mut lines = vec![heading.trim_end().to_owned(), format!("Project: {project}")];
    lines.extend(note.criteria.iter().cloned());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list the user cannot run as approved must not reach the user.
    /// A card the user has not refined waits for the user, while a
    /// picked card in progress or needing the user's review runs
    /// without first moving back to ready to start. A card listed
    /// twice gets two workers. A card ready to start that is left out
    /// never reaches the briefing. A card under another heading counts
    /// as listed.
    #[test]
    fn check_run_list_names_each_problem() {
        struct Case {
            name: &'static str,
            run_md: &'static str,
            expected: Vec<&'static str>,
        }
        let cases = [
            Case {
                name: "complete",
                run_md: "# Auto run 2\n\n## Run\n- DEMO-KB-001 demo: retry\n\n\
                         ## Needs your hands\n- DEMO-KB-002 demo: plug in a disk\n",
                expected: Vec::new(),
            },
            Case {
                name: "active-and-review",
                run_md: "# Auto run 2\n\n## Run\n- DEMO-KB-001 demo: retry\n\
                         - DEMO-KB-002 demo: resume\n- DEMO-KB-004 demo: active\n\
                         - DEMO-KB-005 demo: review\n",
                expected: Vec::new(),
            },
            Case {
                name: "draft-or-unknown",
                run_md: "# Auto run 2\n\n## Run\n- DEMO-KB-001 demo: retry\n\
                         - DEMO-KB-002 demo: resume\n- DEMO-KB-003 demo: draft\n\
                         - DEMO-KB-099 demo: typo\n",
                expected: vec![
                    "DEMO-KB-003 is a draft card; a run takes todo, active or in-review cards",
                    "DEMO-KB-099 is not on the board",
                ],
            },
            Case {
                name: "listed-twice",
                run_md: "# Auto run 2\n\n## Run\n- DEMO-KB-001 demo: retry\n\
                         - DEMO-KB-002 demo: resume\n\n## Left out\n- DEMO-KB-001 demo: retry\n",
                expected: vec!["DEMO-KB-001 is listed more than once"],
            },
            Case {
                name: "missing-todo",
                run_md: "# Auto run 2\n\n## Run\n- DEMO-KB-001 demo: retry\n",
                expected: vec!["todo card DEMO-KB-002 is missing from run.md"],
            },
        ];
        let cards: Vec<ListedCard> = [
            ("DEMO-KB-001", Stage::Todo),
            ("DEMO-KB-002", Stage::Todo),
            ("DEMO-KB-003", Stage::Draft),
            ("DEMO-KB-004", Stage::Active),
            ("DEMO-KB-005", Stage::InReview),
        ]
        .into_iter()
        .map(|(key, stage)| ListedCard {
            key: key.parse().unwrap(),
            stage,
            project: String::new(),
            title: String::new(),
            sessions: Vec::new(),
            open_questions: Vec::new(),
            has_criteria: false,
            first_criterion: String::new(),
            depends_on: Vec::new(),
            merge_wait: None,
        })
        .collect();

        for case in cases {
            assert_eq!(
                check_run_list(&cards, &read_run_list(case.run_md)),
                case.expected,
                "{}",
                case.name
            );
        }
    }

    /// The approval card names the run by its number and shows its tier,
    /// and an empty Run starts nothing. A list that lacks any of these
    /// must not reach the user, and each lack gets its own line.
    #[test]
    fn check_run_shape_names_each_lack() {
        let cases = [
            (
                "complete",
                "# Auto run 2\n\nRun tier: T1\n\n## Run\n- DEMO-KB-001 demo: retry\n",
                Ok((2, "T1")),
            ),
            (
                "lacks-everything",
                "## Run\n\n## Left out\n- DEMO-KB-001 demo: retry\n",
                Err(vec![
                    "run.md lacks its '# Auto run N' title",
                    "run.md lacks its run tier; write a line such as 'Run tier: T1' under the \
                     title, with T1, T2 or T3",
                    "run.md lists no card under '## Run'",
                ]),
            ),
        ];

        for (name, run_md, expected) in cases {
            let expected =
                expected.map_err(|lacks| lacks.iter().map(|lack| lack.to_string()).collect());
            assert_eq!(check_run_shape(run_md), expected, "{name}");
        }
    }
}
