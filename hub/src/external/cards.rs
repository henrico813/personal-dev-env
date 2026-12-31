//! Calls the `card` command and reads what it prints. `card` keeps
//! kanban cards in the vault. Read the `Cards` trait first. This is
//! the only file that reads card output.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::str::FromStr;
use std::sync::{LazyLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use jiff::civil::Date;
use regex::Regex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A card key in either shape, such as `DEMO-KB-007` or `AB-1`. A new
/// key's code has 2 to 5 characters and its number 1 to 5 digits. An
/// old key's code may have any length and hold digits, such as
/// `DEMO2-KB-001`. Words such as `ISO-8601` have this shape too, so a
/// key found in a name or in text counts only when `card list` gives it.
pub(crate) const KEY_PATTERN: &str = "[A-Z][A-Z0-9]*-KB-[0-9]{3,}|[A-Z][A-Z0-9]{1,4}-[0-9]{1,5}";
/// A whole card key.
static CARD_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^(?:{KEY_PATTERN})$")).unwrap());
/// A card key at the start of a session name, such as `demo-516-impl`.
/// The word boundary keeps `abcd-123456` from reading as `ABCD-12345`.
static KEY_IN_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"^(?i:{KEY_PATTERN})\b")).unwrap());
/// A card key anywhere in free text, in any case, such as `demo-516,`.
static KEY_IN_TEXT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)\b(?:{KEY_PATTERN})\b")).unwrap());

/// The card sections whose bullets tell the AI model that sorts
/// cards ready to start what the work needs.
const CRITERIA_SECTIONS: [&str; 2] = ["Context", "Acceptance Criteria"];

/// The card section that holds the questions waiting on the user.
pub(crate) const OPEN_QUESTIONS: &str = "Open Questions";

/// The most `card show` calls `CardCli::read_cards` runs at once. Each
/// call starts Python and runs `nobs vault path`, and nobody has checked
/// how many of those the vault's helper takes at once.
const MAX_PARALLEL_SHOWS: usize = 8;

/// How long the hub waits for one `card` call. A `card list --json` of
/// about 3000 notes took 71 seconds on a busy share, so the limit
/// leaves room for that, and a call stuck for good no longer stops
/// the hub.
const CARD_CALL_LIMIT: Duration = Duration::from_secs(300);

/// How often `CardCli` checks whether a `card` call has ended.
const CARD_CALL_POLL: Duration = Duration::from_millis(20);

/// Calls the `card` command. `CardCli` runs the real one; tests use
/// `InMemoryCards` from `tests/common`.
pub trait Cards {
    /// Returns every card from one `card list --json` call, in its
    /// order.
    fn list_cards(&self) -> Result<Vec<ListedCard>, CardError>;
    /// Returns what `list_cards` does, with the notes `card` skipped. A
    /// caller that acts on a card's absence, such as by closing its
    /// worker, reads `skipped`. This default skips no note.
    fn list_cards_and_skipped(&self) -> Result<CardList, CardError> {
        let cards = self.list_cards()?;
        Ok(CardList {
            cards,
            skipped: Vec::new(),
        })
    }
    /// Returns the keys of cards ready to start, in `card list` order.
    fn list_todo(&self) -> Result<Vec<CardKey>, CardError>;
    /// Returns a card's title, project, stage, session IDs, open
    /// questions and criteria.
    fn read_card(&self, key: &CardKey) -> Result<CardNote, CardError>;
    /// Reads each card in `keys` and returns the results in the same
    /// order. This default reads one card at a time.
    fn read_cards(&self, keys: &[CardKey]) -> Vec<Result<CardNote, CardError>> {
        keys.iter().map(|key| self.read_card(key)).collect()
    }
    /// Returns the `card board` counts, their limits, and the cards waiting
    /// on people outside the team.
    fn read_board(&self) -> Result<CardBoard, CardError>;
    /// Adds one line to the card's Log.
    fn add_note(&self, key: &CardKey, text: &str) -> Result<(), CardError>;
    /// Adds a running agent's session ID to the card's sessions list.
    /// `card` reads the ID from Herdr, so the agent must still run.
    fn link_session(&self, key: &CardKey, agent_name: &str) -> Result<(), CardError>;
    /// Moves a card ready to start into progress. `card` refuses a
    /// start past the work limit, with its reason.
    fn move_to_active(&self, key: &CardKey) -> Result<(), CardError>;
    /// Makes a draft card in `project` from a file laid out as
    /// `card new --from` reads, and returns the new card's key.
    fn create_draft_card(&self, project: &str, file: &Path) -> Result<CardKey, CardError>;
    /// Replaces the card's Context and Acceptance Criteria with those
    /// of `file`, in one write of the note.
    fn replace_context_and_criteria(&self, key: &CardKey, file: &Path) -> Result<(), CardError>;
    /// Moves a draft card to todo. `card` refuses a draft that is not
    /// ready, with its reason.
    fn move_to_todo(&self, key: &CardKey) -> Result<(), CardError>;
    /// Adds `text` as a new entry at the end of a section; in Open
    /// Questions `card` puts a Q number and today's date in front. Each
    /// later line of `text` must start with two spaces, or `card` reads
    /// it as an entry of its own.
    fn add_entry(&self, key: &CardKey, section: &str, text: &str) -> Result<(), CardError>;
    /// Removes the Open Questions item numbered `Q<number>`. `card`
    /// logs the removal by `hub`, so no Herdr pane is needed.
    fn remove_question(&self, key: &CardKey, number: u32) -> Result<(), CardError>;
    /// Adds `line`, such as `Pick: A`, right under the title of the
    /// card's open question Q`number`, above its other lines. `title`
    /// must be the item's current first line after its
    /// `Q3 asked DATE: ` head, since `card edit` writes it back.
    fn add_question_line(
        &self,
        key: &CardKey,
        number: u32,
        title: &str,
        line: &str,
    ) -> Result<(), CardError>;
}

/// Runs the `card` command.
#[derive(Clone)]
pub struct CardCli {
    program: PathBuf,
    call_limit: Duration,
}

impl CardCli {
    /// Runs `program`, which `main` gives as `card` and adapter tests
    /// give as a script path, so no test changes `PATH`.
    pub fn new(program: PathBuf) -> CardCli {
        CardCli {
            program,
            call_limit: CARD_CALL_LIMIT,
        }
    }

    /// Returns this `CardCli` with another limit per call, so a test of
    /// a `card` that never ends takes a second and not a minute.
    pub fn with_call_limit(self, call_limit: Duration) -> CardCli {
        CardCli { call_limit, ..self }
    }

    /// Runs `card` with `args` and returns what it printed.
    fn run_card(&self, args: &[&str]) -> Result<String, CardError> {
        read_card_output(self.run_card_unchecked(args)?)
    }

    /// Runs `card` with `args` and returns its output, whatever its
    /// exit code. A call still running after `call_limit` is killed and
    /// fails with the command it ran.
    fn run_card_unchecked(&self, args: &[&str]) -> Result<Output, CardError> {
        let mut child = Command::new(&self.program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => CardError::NotInstalled,
                _ => CardError::Failed(format!("cannot run card: {error}")),
            })?;
        let stdout = read_pipe_in_background(child.stdout.take());
        let stderr = read_pipe_in_background(child.stderr.take());
        let deadline = Instant::now() + self.call_limit;
        loop {
            let ended = match child.try_wait() {
                Ok(ended) => ended,
                Err(error) => {
                    kill_without_waiting(child);
                    return Err(CardError::Failed(format!("cannot wait for card: {error}")));
                }
            };
            if let Some(status) = ended {
                // `card` gives its own children other pipes, so both
                // pipes close when `card` ends.
                return Ok(Output {
                    status,
                    stdout: stdout.recv().unwrap_or_default(),
                    stderr: stderr.recv().unwrap_or_default(),
                });
            }
            if Instant::now() >= deadline {
                kill_without_waiting(child);
                return Err(CardError::Failed(format!(
                    "card {} gave no answer in {:?}",
                    args.join(" "),
                    self.call_limit
                )));
            }
            thread::sleep(CARD_CALL_POLL);
        }
    }
}

/// Reads a pipe to its end on a thread of its own, so a `card` that
/// fills one pipe never waits on the hub reading the other.
fn read_pipe_in_background(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            // A read error keeps what was read, as a cut-off output.
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = sender.send(bytes);
    });
    receiver
}

/// Kills `card` and reaps it on a thread of its own. A process stuck in
/// the kernel never ends, and waiting for it would stop the hub.
fn kill_without_waiting(mut child: Child) {
    let _ = child.kill();
    thread::spawn(move || {
        let _ = child.wait();
    });
}

/// Returns what `card` printed, or its standard error as the failure.
fn read_card_output(output: Output) -> Result<String, CardError> {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(CardError::Failed(if stderr.is_empty() {
            format!("card ended with {}", output.status)
        } else {
            stderr
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Turns the failure `card: no card KEY` into `CardError::NoCard`, so a
/// command can refuse an unknown key. Any other failure stays as it is.
fn name_unknown_card(error: CardError, key: &CardKey) -> CardError {
    let unknown_key = format!("no card {}", key.as_str());
    match error {
        CardError::Failed(message) if message.ends_with(&unknown_key) => {
            CardError::NoCard(key.clone())
        }
        other => other,
    }
}

impl Cards for CardCli {
    fn list_cards(&self) -> Result<Vec<ListedCard>, CardError> {
        let printed = self.run_card(&["list", "--json"])?;
        parse_card_list(&printed)
    }

    fn list_cards_and_skipped(&self) -> Result<CardList, CardError> {
        let printed = self.run_card(&["list", "--json"])?;
        Ok(CardList {
            cards: parse_card_list(&printed)?,
            skipped: parse_skipped_notes(&printed)?,
        })
    }

    fn list_todo(&self) -> Result<Vec<CardKey>, CardError> {
        let printed = self.run_card(&["list", "--json", "--stage", Stage::Todo.as_str()])?;
        Ok(parse_card_list(&printed)?
            .into_iter()
            .map(|card| card.key)
            .collect())
    }

    fn read_card(&self, key: &CardKey) -> Result<CardNote, CardError> {
        let printed = self
            .run_card(&["show", key.as_str(), "--json"])
            .map_err(|error| name_unknown_card(error, key))?;
        parse_card_note(&printed)
    }

    /// Runs up to `MAX_PARALLEL_SHOWS` `card show` calls side by side,
    /// so 8 calls take about as long as one.
    fn read_cards(&self, keys: &[CardKey]) -> Vec<Result<CardNote, CardError>> {
        let mut notes = Vec::with_capacity(keys.len());
        for batch in keys.chunks(MAX_PARALLEL_SHOWS) {
            // Scoped threads may borrow `self` and the keys, since the
            // scope waits for every thread before it returns.
            thread::scope(|scope| {
                let readers: Vec<_> = batch
                    .iter()
                    .map(|key| scope.spawn(move || self.read_card(key)))
                    .collect();
                for reader in readers {
                    // A reader only panics on a bug, so pass the panic on.
                    let note = reader
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
                    notes.push(note);
                }
            });
        }
        notes
    }

    fn read_board(&self) -> Result<CardBoard, CardError> {
        let printed = self.run_card(&["board"])?;
        let counts = parse_board_counts(&printed)
            .ok_or_else(|| CardError::Failed("card board printed no counts".to_owned()))?;
        Ok(CardBoard {
            counts,
            blocked: parse_blocked_cards(&printed),
        })
    }

    fn add_note(&self, key: &CardKey, text: &str) -> Result<(), CardError> {
        self.run_card(&["note", "--", key.as_str(), text]).map(drop)
    }

    fn link_session(&self, key: &CardKey, agent_name: &str) -> Result<(), CardError> {
        // Neither value is user text, and neither can start with a dash.
        self.run_card(&["link", key.as_str(), "--session", agent_name])
            .map(drop)
    }

    fn move_to_active(&self, key: &CardKey) -> Result<(), CardError> {
        self.run_card(&["move", key.as_str(), Stage::Active.as_str()])
            .map(drop)
    }

    fn create_draft_card(&self, project: &str, file: &Path) -> Result<CardKey, CardError> {
        let file = file.to_string_lossy();
        // `card` asks Herdr for an author unless one is named, and the
        // hub may run outside a pane.
        let printed = self.run_card(&["new", project, "--from", &file, "--by", "hub"])?;
        // `card new` prints the note's name, such as `DEMO-12 Retry uploads`.
        let key = printed.split_whitespace().next().unwrap_or_default();
        key.parse().map_err(|_| {
            CardError::Failed(format!("card new printed no card key: {}", printed.trim()))
        })
    }

    fn replace_context_and_criteria(&self, key: &CardKey, file: &Path) -> Result<(), CardError> {
        let file = file.to_string_lossy();
        self.run_card(&["set", key.as_str(), "--from", &file])
            .map(drop)
    }

    fn move_to_todo(&self, key: &CardKey) -> Result<(), CardError> {
        // As in `create_draft_card`, `card move` asks Herdr for an author
        // unless one is named.
        self.run_card(&["move", key.as_str(), Stage::Todo.as_str(), "--by", "hub"])
            .map(drop)
    }

    fn add_entry(&self, key: &CardKey, section: &str, text: &str) -> Result<(), CardError> {
        self.run_card(&["add", "--", key.as_str(), section, text])
            .map(drop)
    }

    fn remove_question(&self, key: &CardKey, number: u32) -> Result<(), CardError> {
        let item = format!("Q{number}");
        self.run_card(&[
            "edit",
            "--remove",
            "--by",
            "hub",
            "--",
            key.as_str(),
            OPEN_QUESTIONS,
            &item,
        ])
        .map(drop)
    }

    fn add_question_line(
        &self,
        key: &CardKey,
        number: u32,
        title: &str,
        line: &str,
    ) -> Result<(), CardError> {
        let item = format!("Q{number}");
        // `card edit` replaces the title line and puts the indented line
        // right under it, so the item's own later lines stay.
        let text = format!("{title}\n  {line}");
        self.run_card(&[
            "edit",
            "--by",
            "hub",
            "--",
            key.as_str(),
            OPEN_QUESTIONS,
            &item,
            &text,
        ])
        .map(drop)
    }
}

/// A card key in upper case, such as `DEMO-516` or `DEMO-KB-007`.
/// Reading one from JSON checks its form, so a parked record cannot
/// hold a bad key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct CardKey(String);

impl CardKey {
    /// Returns the key a session name starts with when `board` holds
    /// it, such as `DEMO-516` for `demo-516-impl`. `board` holds the
    /// keys `Cards::list_cards` gave, so `merge-553` gives `None` unless
    /// a card has the key `MERGE-553`.
    pub(crate) fn find_card_in_name(name: &str, board: &BTreeSet<CardKey>) -> Option<CardKey> {
        CardKey::find_in_name(name).filter(|key| board.contains(key))
    }

    /// Returns the start of a session name that has a key's shape, such
    /// as `MERGE-553` for `merge-553`, without asking `card list`. Only a
    /// caller that checks the key itself uses it, such as by reading the
    /// card or comparing it with a run's keys.
    pub(crate) fn find_in_name(name: &str) -> Option<CardKey> {
        KEY_IN_NAME
            .find(name)
            .map(|found| CardKey(found.as_str().to_uppercase()))
    }

    /// Returns every key named in free text, in any case, that `board`
    /// holds, such as the user's own words approving an auto run.
    pub(crate) fn find_all_in_text(text: &str, board: &BTreeSet<CardKey>) -> Vec<CardKey> {
        KEY_IN_TEXT
            .find_iter(text)
            .map(|found| CardKey(found.as_str().to_uppercase()))
            .filter(|key| board.contains(key))
            .collect()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the key in lower case, as branch and folder names hold
    /// it.
    pub(crate) fn to_lowercase(&self) -> String {
        self.0.to_lowercase()
    }

    /// Returns the code and the number, such as `("DEMO-KB", 7)` for
    /// `DEMO-KB-007`. A number too long for `u64` sorts last.
    fn split_code_and_number(&self) -> (&str, u64) {
        // Every key ends in a dash and its digits.
        let (code, number) = self.0.rsplit_once('-').unwrap_or((&self.0, ""));
        (code, number.parse().unwrap_or(u64::MAX))
    }
}

/// Sorts by code, then by number as a number, so `ABC-99` comes
/// before `ABC-100`.
impl Ord for CardKey {
    fn cmp(&self, other: &CardKey) -> Ordering {
        self.split_code_and_number()
            .cmp(&other.split_code_and_number())
            // Keys such as `ABC-07` and `ABC-7` differ only in text.
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for CardKey {
    fn partial_cmp(&self, other: &CardKey) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Reads a key in any case, as a user may type it, such as
/// `demo-kb-007`.
impl FromStr for CardKey {
    type Err = String;

    fn from_str(text: &str) -> Result<CardKey, String> {
        let upper = text.to_uppercase();
        if CARD_KEY.is_match(&upper) {
            Ok(CardKey(upper))
        } else {
            Err(format!("{text} is not a card key"))
        }
    }
}

/// Lets a parked record's `card` field be read as a checked key.
impl TryFrom<String> for CardKey {
    type Error = String;

    fn try_from(text: String) -> Result<CardKey, String> {
        text.parse()
    }
}

/// A card's stage, in kanban board order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Draft,
    Todo,
    Active,
    InReview,
    /// Waits only on people outside the team, such as another team's
    /// reviewers. No limit counts it.
    Blocked,
    Done,
    Dropped,
}

impl Stage {
    /// Returns `card`'s word for the stage, such as `in-review`. The hub
    /// passes stage words to `card` and reads them from it only through
    /// this table. Board titles, briefing headings and JSON keys keep
    /// their own spelling.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Stage::Draft => "draft",
            Stage::Todo => "todo",
            Stage::Active => "active",
            Stage::InReview => "in-review",
            Stage::Blocked => "blocked",
            Stage::Done => "done",
            Stage::Dropped => "dropped",
        }
    }

    /// Returns the stage `card` names with `word`, or `None` for a word
    /// this hub does not know.
    fn from_word(word: &str) -> Option<Stage> {
        [
            Stage::Draft,
            Stage::Todo,
            Stage::Active,
            Stage::InReview,
            Stage::Blocked,
            Stage::Done,
            Stage::Dropped,
        ]
        .into_iter()
        .find(|stage| stage.as_str() == word)
    }
}

/// One card of `card list --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedCard {
    pub key: CardKey,
    pub stage: Stage,
    /// The folder the card is in, such as `DevEnv`.
    pub project: String,
    pub title: String,
    /// Session IDs, oldest first.
    pub sessions: Vec<String>,
    /// The Open Questions items, in note order.
    pub open_questions: Vec<OpenItem>,
    /// True when Acceptance Criteria holds at least one criterion.
    pub has_criteria: bool,
    /// The first criterion's text, or empty without one.
    pub first_criterion: String,
    /// The `depends_on` keys as the card gives them, such as `DEMO-1`.
    /// A key may name no card, so each stays text until it is looked up.
    pub depends_on: Vec<String>,
    /// Why the newest `card merged` left this open card in its stage,
    /// such as `3 unticked in Acceptance Criteria`. `None` for a card
    /// no merge left open.
    pub merge_wait: Option<String>,
}

/// A note `card` left out because its read gave no answer, as on a
/// stuck network share. Its file name holds `key`, so the card may
/// still exist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedNote {
    pub key: CardKey,
    pub path: String,
}

/// What `card list --json` gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardList {
    pub cards: Vec<ListedCard>,
    pub skipped: Vec<SkippedNote>,
}

impl CardList {
    /// Returns one problem line per skipped note, such as
    /// `cards: skipped /v/Demo/DEMO-KB-007 Retry.md, no answer`.
    pub fn describe_skipped(&self) -> Vec<String> {
        self.skipped
            .iter()
            .map(|note| format!("cards: skipped {}, no answer", note.path))
            .collect()
    }
}

/// One Open Questions item, as `card` numbers and dates it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OpenItem {
    /// The item's Q number, which stays until the item is answered.
    pub number: u32,
    /// The day it was asked, or `None` for an item typed by hand.
    pub asked: Option<Date>,
    /// The item's first line, after its `Q4 asked 2026-11-25: ` head.
    pub text: String,
    /// The later lines, with their two-space indent taken off.
    pub lines: Vec<String>,
}

/// What `card show --json` gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardNote {
    /// The card's title, such as `Retry failed uploads`.
    pub title: String,
    /// The folder the card is in, such as `DevEnv`.
    pub project: String,
    /// The SHA-256, in lowercase hex, of the title and each section
    /// but the Log. A note or a move adds only a Log line, so this
    /// changes only when the card's own text does.
    pub content_sha256: String,
    /// The card's stage, or `None` for a stage word this hub does not
    /// know.
    pub stage: Option<Stage>,
    /// Session IDs, oldest first.
    pub sessions: Vec<String>,
    /// The Log's `session: NAME (kind ID)` lines, oldest first, which
    /// `card link --session` writes for each new session.
    pub logged_sessions: Vec<LoggedSession>,
    /// The Log's dated lines, oldest first.
    pub log: Vec<LogLine>,
    /// The Open Questions items, in note order.
    pub open_questions: Vec<OpenItem>,
    /// The bullets of Context and Acceptance Criteria, in note order.
    pub criteria: Vec<String>,
    /// The text under the Context heading, without the `---` line
    /// each section starts with.
    pub context: String,
    /// The text under the Acceptance Criteria heading.
    pub acceptance_criteria: String,
    /// The text under the Decisions heading.
    pub decisions: String,
    /// The front matter's plan notes, such as `DEMO-12 Retry uploads`.
    pub plans: Vec<String>,
    /// The front matter's pull request links.
    pub prs: Vec<String>,
    /// The newest Log line that starts `next: `, such as `review PR
    /// #498`, which the hub writes when it hands the card to the user
    /// for review.
    pub next_step: Option<String>,
    /// The path in the newest Log line that holds `paused; handoff
    /// <path>` in any letter case, such as `- 2026-11-10 todo: by
    /// worker-1. Paused; handoff /h/demo-1.md`. `None` when there is no
    /// such line or a later move to `active` resumed the work.
    pub paused_handoff: Option<String>,
}

/// One Log line `session: NAME (kind ID)`, a session Herdr showed for
/// the agent named NAME when `card link` ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedSession {
    pub name: String,
    pub session_id: String,
}

/// One dated Log line, such as `- 2026-11-10 active: by worker-1`. The
/// Log keeps a day and no time of day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub day: Date,
    /// The words after the day, such as `active: by worker-1`.
    pub text: String,
}

/// What `card board` gives. `board_over` and `board_under` events
/// keep these fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardBoardCounts {
    pub active: u32,
    pub in_review: u32,
    pub active_limit: u32,
    pub in_review_limit: u32,
}

impl CardBoardCounts {
    /// Returns true when a limited stage holds more cards than its
    /// limit.
    pub fn is_over(&self) -> bool {
        self.active > self.active_limit || self.in_review > self.in_review_limit
    }
}

/// Writes the counts as `card board` prints them, such as
/// `active 10 of 8, in-review 18 of 6`.
impl fmt::Display for CardBoardCounts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} {} of {}, {} {} of {}",
            Stage::Active.as_str(),
            self.active,
            self.active_limit,
            Stage::InReview.as_str(),
            self.in_review,
            self.in_review_limit
        )
    }
}

/// What `card board` gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBoard {
    pub counts: CardBoardCounts,
    /// The cards waiting on people outside the team, oldest first.
    pub blocked: Vec<BlockedCard>,
}

impl CardBoard {
    /// Returns a line such as `blocked 2, oldest 8 days`, or `None`
    /// when the list is empty.
    pub fn format_blocked_line(&self) -> Option<String> {
        let oldest = self.blocked.iter().map(|card| card.days).max()?;
        Some(format!(
            "{} {}, oldest {}",
            Stage::Blocked.as_str(),
            self.blocked.len(),
            format_days(oldest)
        ))
    }
}

/// A card from the `card board` list that waits on people outside
/// the team.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedCard {
    pub key: CardKey,
    /// Whole days since the card moved to the stage.
    pub days: u32,
    pub title: String,
    /// Who the card waits on, from the move's `--why`, or empty.
    pub reason: String,
}

/// Returns `1 day` or `N days`.
pub fn format_days(days: u32) -> String {
    match days {
        1 => "1 day".to_owned(),
        _ => format!("{days} days"),
    }
}

/// A card call that failed.
#[derive(Debug)]
pub enum CardError {
    NotInstalled,
    /// `card show` found no card with this key.
    NoCard(CardKey),
    /// `card` exited nonzero, with its standard error, or printed text
    /// the hub cannot read.
    Failed(String),
}

/// Writes the message `main` prints after `hub: `.
impl fmt::Display for CardError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CardError::NotInstalled => formatter.write_str("the card command is not installed"),
            // The words `card` itself prints for an unknown key.
            CardError::NoCard(key) => write!(formatter, "card: no card {}", key.as_str()),
            CardError::Failed(message) => formatter.write_str(message),
        }
    }
}

/// Lets `HubError::source` return it.
impl std::error::Error for CardError {}

/// One card as `card list --json` or `card show --json` prints it, with
/// `sections` from `card show` only. A field `card` leaves out reads as empty.
#[derive(Default, Deserialize)]
#[serde(default)]
struct CardJson {
    key: String,
    title: String,
    stage: String,
    project: String,
    /// Plan links, such as `[[DEMO-12 Retry uploads]]`.
    plans: Vec<String>,
    prs: Vec<String>,
    /// Entries such as `opencode ses_0a1b2c3d4e5f`, with the ID last.
    sessions: Vec<String>,
    open_questions: Vec<OpenItem>,
    has_criteria: bool,
    first_criterion: String,
    depends_on: Vec<String>,
    /// Empty for a card no merge left open.
    merge_wait: String,
    sections: BTreeMap<String, String>,
    /// The path of a note `card` could not read, or empty.
    skipped: String,
}

/// Reads `card list --json`. A card whose key or stage this hub does
/// not know is left out.
fn parse_card_list(text: &str) -> Result<Vec<ListedCard>, CardError> {
    let cards: Vec<CardJson> = parse_json(text)?;
    Ok(cards
        .into_iter()
        .filter_map(|card| {
            Some(ListedCard {
                key: card.key.parse().ok()?,
                stage: Stage::from_word(&card.stage)?,
                project: card.project,
                title: card.title,
                sessions: read_session_ids(&card.sessions),
                open_questions: card.open_questions,
                has_criteria: card.has_criteria,
                first_criterion: card.first_criterion,
                depends_on: card.depends_on,
                merge_wait: Some(card.merge_wait).filter(|why| !why.is_empty()),
            })
        })
        .collect())
}

/// Reads the entries of `card list --json` that name a note `card`
/// could not read. They have no stage, so `parse_card_list` leaves
/// them out.
fn parse_skipped_notes(text: &str) -> Result<Vec<SkippedNote>, CardError> {
    let entries: Vec<CardJson> = parse_json(text)?;
    Ok(entries
        .into_iter()
        .filter(|card| !card.skipped.is_empty())
        .filter_map(|card| {
            Some(SkippedNote {
                key: card.key.parse().ok()?,
                path: card.skipped,
            })
        })
        .collect())
}

/// Reads `card show --json`, taking criteria from the `- ` lines of Context
/// and Acceptance Criteria. The Log gives the logged sessions and the
/// newest `next: ` line, such as `- 2026-11-11 note (hub): next: review PR #498`.
/// The Log also gives the handoff of an unresumed pause note.
fn parse_card_note(text: &str) -> Result<CardNote, CardError> {
    let card: CardJson = parse_json(text)?;
    let mut criteria = Vec::new();
    for name in CRITERIA_SECTIONS {
        let section = card.sections.get(name).map_or("", String::as_str);
        criteria.extend(
            section
                .lines()
                .filter(|line| line.starts_with("- "))
                .map(str::to_owned),
        );
    }
    let mut logged_sessions = Vec::new();
    let mut log_lines = Vec::new();
    let mut next_step = None;
    let mut paused_handoff = None;
    let log = card.sections.get("Log").map_or("", String::as_str);
    for line in log.lines() {
        let Some((day, words)) = line
            .strip_prefix("- ")
            .and_then(|entry| entry.split_once(' '))
        else {
            continue;
        };
        if let Ok(day) = day.parse::<Date>() {
            log_lines.push(LogLine {
                day,
                text: words.to_owned(),
            });
        }
        // A `card note` line reads `note (who): next: ...`.
        let text = words.split_once("): ").map_or(words, |(_, text)| text);
        if let Some(step) = text.strip_prefix("next: ") {
            next_step = Some(step.trim().to_owned());
        }
        // A move to active, such as `active: by worker-1`, resumes
        // paused work.
        if words.starts_with("active: ") {
            paused_handoff = None;
        }
        if let Some(path) = find_paused_handoff(words) {
            paused_handoff = Some(path);
        }
        logged_sessions.extend(parse_logged_session(words));
    }
    Ok(CardNote {
        stage: Stage::from_word(&card.stage),
        sessions: read_session_ids(&card.sessions),
        plans: card
            .plans
            .iter()
            .map(|plan| {
                plan.trim_start_matches("[[")
                    .trim_end_matches("]]")
                    .to_owned()
            })
            .collect(),
        content_sha256: hash_card_content(&card.title, &card.sections),
        title: card.title,
        project: card.project,
        prs: card.prs,
        open_questions: card.open_questions,
        logged_sessions,
        log: log_lines,
        criteria,
        context: read_section_text(&card.sections, "Context"),
        acceptance_criteria: read_section_text(&card.sections, "Acceptance Criteria"),
        decisions: read_section_text(&card.sections, "Decisions"),
        next_step,
        paused_handoff,
    })
}

/// Returns the SHA-256 of `# TITLE` and then, for each section but
/// the Log in name order, `## NAME` and its trimmed text, one per line,
/// with `\r\n` read as `\n`. Saved proposals and declines hold this
/// hash, so a change to what is hashed makes every one of them stop
/// matching its card.
fn hash_card_content(title: &str, sections: &BTreeMap<String, String>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("# {title}\n"));
    for (name, text) in sections {
        if name == "Log" {
            continue;
        }
        let text = text.replace("\r\n", "\n");
        hasher.update(format!("## {name}\n{}\n", text.trim()));
    }
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Returns the path after `paused; handoff ` in a Log line's words, in
/// any letter case, such as `/h/demo-1.md` from
/// `todo: by worker-1. Paused; handoff /h/demo-1.md`.
fn find_paused_handoff(words: &str) -> Option<String> {
    const PAUSE_NOTE: &str = "paused; handoff ";
    // ASCII lowercasing keeps byte offsets, so `start` also indexes `words`.
    let start = words.to_ascii_lowercase().find(PAUSE_NOTE)? + PAUSE_NOTE.len();
    let path = words[start..].trim();
    let has_path = !path.is_empty();
    has_path.then(|| path.to_owned())
}

/// Returns the text under the heading `name`, such as `Context`,
/// without the `---` line a card's section starts with.
fn read_section_text(sections: &BTreeMap<String, String>, name: &str) -> String {
    let text = sections.get(name).map_or("", String::as_str).trim();
    text.strip_prefix("---").unwrap_or(text).trim().to_owned()
}

/// Reads JSON that `card` printed, or fails with the reason.
fn parse_json<T: DeserializeOwned>(text: &str) -> Result<T, CardError> {
    serde_json::from_str(text).map_err(|error| {
        CardError::Failed(format!("card printed JSON the hub cannot read: {error}"))
    })
}

/// Returns the ID in each `sessions` entry, such as `ses_1` from
/// `opencode ses_1`.
fn read_session_ids(entries: &[String]) -> Vec<String> {
    entries
        .iter()
        .filter_map(|entry| entry.split_whitespace().last())
        .map(str::to_owned)
        .collect()
}

/// Reads a Log line's words after the date, such as
/// `session: demo-kb-007-impl (opencode ses_1)`, where the ID is the
/// last word in the parentheses.
fn parse_logged_session(words: &str) -> Option<LoggedSession> {
    let (name, kind_and_id) = words.strip_prefix("session: ")?.split_once(" (")?;
    let session_id = kind_and_id
        .trim_end()
        .strip_suffix(')')?
        .split_whitespace()
        .last()?;
    Some(LoggedSession {
        name: name.to_owned(),
        session_id: session_id.to_owned(),
    })
}

/// Reads `card board` text. Returns `None` when the text lacks its
/// `active N of M, in-review N of M` line.
fn parse_board_counts(text: &str) -> Option<CardBoardCounts> {
    text.lines().find_map(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [
            active_word,
            active,
            "of",
            active_limit,
            in_review_word,
            in_review,
            "of",
            in_review_limit,
        ] = words[..]
        else {
            return None;
        };
        if Stage::from_word(active_word) != Some(Stage::Active)
            || Stage::from_word(in_review_word) != Some(Stage::InReview)
        {
            return None;
        }
        Some(CardBoardCounts {
            active: active.parse().ok()?,
            in_review: in_review.parse().ok()?,
            active_limit: active_limit.trim_end_matches(',').parse().ok()?,
            in_review_limit: in_review_limit.parse().ok()?,
        })
    })
}

/// Reads the `card board` list for the stage that waits on people
/// outside the team. Each card is a `- KEY N days` line, then its
/// title and its reason, each indented two spaces. `card board` text
/// without the list gives none.
fn parse_blocked_cards(text: &str) -> Vec<BlockedCard> {
    let mut lines = text
        .lines()
        .skip_while(|line| !is_list_heading(line, Stage::Blocked))
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .peekable();
    let mut cards = Vec::new();
    while let Some(line) = lines.next() {
        let Some(entry) = line.strip_prefix("- ") else {
            continue;
        };
        let mut words = entry.split_whitespace();
        let key = words.next().and_then(|word| word.parse().ok());
        let days = words.next().and_then(|word| word.parse().ok());
        let mut details = Vec::new();
        while let Some(detail) = lines.next_if(|next| next.starts_with("  ")) {
            details.push(detail.trim().to_owned());
        }
        let (Some(key), Some(days)) = (key, days) else {
            continue;
        };
        let mut details = details.into_iter();
        cards.push(BlockedCard {
            key,
            days,
            title: details.next().unwrap_or_default(),
            reason: details.next().unwrap_or_default(),
        });
    }
    cards
}

/// Returns true for the line that heads a `card board` list of cards
/// in `stage`, such as `IN-REVIEW, oldest first (2)`.
fn is_list_heading(line: &str, stage: Stage) -> bool {
    let heading = line.split(',').next().unwrap_or_default();
    Stage::from_word(&heading.to_lowercase()) == Some(stage)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hub finds a worker's card from its name to show it, tidy it
    /// and send it timed messages. Missing a key of any length cuts the
    /// worker off from its card. Reading `abcd-123456` as `ABCD-12345`,
    /// or `merge-553` as a card that `card list` lacks, ties a session
    /// to the wrong card.
    #[test]
    fn find_card_in_name_reads_every_form() {
        let board: BTreeSet<CardKey> = [
            "AB-1",
            "ABC-12",
            "ABCD-1234",
            "ABCDE-12345",
            "ABCD-12345",
            "DEMO-KB-007",
        ]
        .map(|key| key.parse().unwrap())
        .into();
        let cases = [
            ("ab-1-impl", Some("AB-1")),
            ("abc-12-impl", Some("ABC-12")),
            ("abcd-1234-impl", Some("ABCD-1234")),
            ("abcde-12345-impl", Some("ABCDE-12345")),
            ("demo-kb-007-impl", Some("DEMO-KB-007")),
            ("abcd-123456-impl", None),
            ("merge-553", None),
        ];

        for (name, key) in cases {
            let found = CardKey::find_card_in_name(name, &board);

            assert_eq!(found.as_ref().map(CardKey::as_str), key, "{name}");
        }
    }

    /// The hub reads card keys from the user's own approval words and
    /// from reports. A word such as `ISO-8601` read as a key names a
    /// card the run lacks, which blocks the approval, but a card that
    /// really has such a key must still count.
    #[test]
    fn find_all_in_text_keeps_board_keys() {
        let text = "Run demo-516 per ISO-8601 after merge-553.";
        let boards: [&[&str]; 2] = [&["DEMO-516"], &["DEMO-516", "ISO-8601", "MERGE-553"]];

        for board_keys in boards {
            let board = board_keys.iter().map(|key| key.parse().unwrap()).collect();

            let found = CardKey::find_all_in_text(text, &board);

            let found: Vec<&str> = found.iter().map(CardKey::as_str).collect();
            assert_eq!(found, board_keys);
        }
    }

    /// Status, the board and the run brief list cards in key order. A
    /// number sorted as text puts `ABC-100` before `ABC-99`, which hides
    /// the newest card among the oldest. A `-KB-` code past three
    /// digits must keep the whole number, and a leading zero must not
    /// pull `ABC-07` apart from `ABC-7`.
    #[test]
    fn card_keys_sort_by_code_then_number() {
        let mut keys: Vec<CardKey> = [
            "ABC-100",
            "DEMO-KB-1000",
            "ABC-99",
            "DEMO-KB-999",
            "ABC-7",
            "ABC-07",
        ]
        .map(|key| key.parse().unwrap())
        .into();

        keys.sort();

        let sorted: Vec<&str> = keys.iter().map(CardKey::as_str).collect();
        assert_eq!(
            sorted,
            [
                "ABC-07",
                "ABC-7",
                "ABC-99",
                "ABC-100",
                "DEMO-KB-999",
                "DEMO-KB-1000"
            ]
        );
    }

    /// `run_status` and `run_brief` show the days and reason of each
    /// card waiting on people outside the team from this list, and an
    /// empty list prints none. A card read wrong tells the user the
    /// wrong team to chase.
    #[test]
    fn parse_blocked_cards_reads_list_or_none() {
        let board = "active 3 of 8, in-review 2 of 6\n\
                     blocked 2, oldest 8 days\n\
                     \n\
                     IN-REVIEW, oldest first (2)\n\
                     - DEMO-KB-001 2026-11-02\n  \
                       Fix the docs\n\
                     \n\
                     BLOCKED, oldest first (2)\n\
                     - DEMO-KB-003 8 days\n  \
                       Retry failed uploads\n  \
                       platform team's review\n\
                     - DEMO-KB-009 1 day\n  \
                       Add a cache\n";
        let no_blocked = "active 3 of 8, in-review 2 of 6\n\
                          \n\
                          IN-REVIEW, oldest first (2)\n\
                          - DEMO-KB-001 2026-11-02\n  \
                            Fix the docs\n";

        let blocked = parse_blocked_cards(board);

        assert_eq!(
            blocked,
            [
                BlockedCard {
                    key: "DEMO-KB-003".parse().unwrap(),
                    days: 8,
                    title: "Retry failed uploads".to_owned(),
                    reason: "platform team's review".to_owned(),
                },
                BlockedCard {
                    key: "DEMO-KB-009".parse().unwrap(),
                    days: 1,
                    title: "Add a cache".to_owned(),
                    reason: String::new(),
                },
            ]
        );
        assert_eq!(parse_blocked_cards(no_blocked), []);
    }

    /// `run_brief` and `run_status` print the board line from these
    /// counts, and the user decides from it whether to review before
    /// starting more. A limit or count read from the wrong word
    /// misleads the user, and the status JSON also gives these counts
    /// to scripts.
    #[test]
    fn parse_board_counts_reads_counts_or_none() {
        let board = "draft 79  todo 7  active 9\n\
                     in-review 24  blocked 0\n\
                     done 43  dropped 4\n\
                     active 9 of 8, in-review 24 of 6\n\
                     \n\
                     IN-REVIEW, oldest first (24)\n\
                     - DEMO-KB-001 2026-11-02\n  \
                       Fix the docs\n";
        let cases = [
            (
                "board",
                board,
                Some(CardBoardCounts {
                    active: 9,
                    in_review: 24,
                    active_limit: 8,
                    in_review_limit: 6,
                }),
            ),
            ("no-counts", "card: no default vault\n", None),
        ];

        for (case_name, text, expected) in cases {
            assert_eq!(parse_board_counts(text), expected, "{case_name}");
        }
    }

    /// The AI model sorts cards ready to start from `run_auto_todo`'s
    /// text, and `run_start` copies a card's sections into its worker's
    /// handoff. A title, project, criterion or section read wrong, or a
    /// Log line read as a criterion, gives both wrong facts.
    #[test]
    fn parse_card_note_reads_title_project_sections() {
        let card_show = r#"{
            "key": "DEMO-KB-001",
            "title": "Retry failed uploads",
            "stage": "todo",
            "project": "Demo",
            "sections": {
                "Context": "---\n\n- Uploads fail on a slow link.",
                "Acceptance Criteria": "---\n\n- [ ] A failed upload retries.",
                "Decisions": "---\n\n- Retry three times.",
                "Log": "---\n\n- 2026-11-10 todo: by the user"
            }
        }"#;

        let note = parse_card_note(card_show).unwrap();

        assert_eq!(
            note,
            CardNote {
                title: "Retry failed uploads".to_owned(),
                project: "Demo".to_owned(),
                stage: Some(Stage::Todo),
                criteria: vec![
                    "- Uploads fail on a slow link.".to_owned(),
                    "- [ ] A failed upload retries.".to_owned(),
                ],
                context: "- Uploads fail on a slow link.".to_owned(),
                acceptance_criteria: "- [ ] A failed upload retries.".to_owned(),
                decisions: "- Retry three times.".to_owned(),
                log: vec![LogLine {
                    day: jiff::civil::date(2026, 11, 10),
                    text: "todo: by the user".to_owned(),
                }],
                // The hash has its own test below.
                content_sha256: note.content_sha256.clone(),
                ..CardNote::default()
            }
        );
    }

    /// Returns the content hash of the draft `DEMO-KB-001`, titled
    /// `Retry failed uploads`, as `card show --json` gives it with this
    /// Context and Log.
    fn hash_shown_card(context: &str, log: &str) -> String {
        let card = serde_json::json!({
            "key": "DEMO-KB-001",
            "title": "Retry failed uploads",
            "stage": "draft",
            "project": "Demo",
            "sections": {"Context": context, "Log": log},
        });
        parse_card_note(&card.to_string()).unwrap().content_sha256
    }

    /// A proposal and a decline are matched to a draft by this hash.
    /// A hash that moved with the Log would bring a declined refinement
    /// back after any note, and one that ignored the Context would let
    /// a refinement land on text the user has since changed.
    #[test]
    fn parse_card_note_hashes_text_without_log() {
        let first = hash_shown_card("---\n\n- Uploads fail.", "---\n\n- 2026-11-10 draft");
        let with_note = hash_shown_card(
            "---\n\n- Uploads fail.",
            "---\n\n- 2026-11-10 draft\n- 2026-11-11 note (hub): seen",
        );
        let edited = hash_shown_card(
            "---\n\n- Uploads fail on a slow link.",
            "---\n\n- 2026-11-10 draft",
        );

        // SHA-256 of "# Retry failed uploads\n## Context\n---\n\n- Uploads fail.\n".
        assert_eq!(
            first,
            "d42695097d3141aaf50d27146d37044eea8ad909216c60493476ceaf6bd55110"
        );
        assert_eq!(with_note, first);
        assert_ne!(edited, first);
    }

    /// A note saved with `\r\n` line ends holds the same text as one
    /// with `\n`. A hash that differed would mark its draft as changed
    /// and remove the draft's proposals as stale.
    #[test]
    fn parse_card_note_hashes_crlf_as_lf() {
        let log = "---\n\n- 2026-11-10 draft";

        let with_lf = hash_shown_card("---\n\n- Uploads fail.", log);
        let with_crlf = hash_shown_card("---\r\n\r\n- Uploads fail.", log);

        assert_eq!(with_crlf, with_lf);
    }

    /// The details page lists the pull request links, and a card in
    /// review with no open pull request shows the newest `next:` line.
    /// An older `next:` line winning sends the user to work already done.
    #[test]
    fn parse_card_note_reads_plans_prs_next() {
        let card_show = r#"{
            "plans": ["[[DEMO-12 Retry failed uploads]]"],
            "prs": ["https://github.com/demo/app/pull/498"],
            "sections": {
                "Log": "- 2026-11-10 note (hub): next: read plan DEMO-12\n- 2026-11-11 note (hub): next: review PR #498"
            }
        }"#;

        let note = parse_card_note(card_show).unwrap();

        assert_eq!(note.plans, ["DEMO-12 Retry failed uploads"]);
        assert_eq!(note.prs, ["https://github.com/demo/app/pull/498"]);
        assert_eq!(note.next_step.as_deref(), Some("review PR #498"));
    }

    /// Park saves the session an agent was launched as, read from these
    /// lines, when Herdr shows a nested run's session instead. A wrong
    /// name or ID parks the wrong session, and a reopen resumes it.
    #[test]
    fn parse_card_note_reads_logged_sessions() {
        let card_show = r#"{
            "sections": {
                "Log": "- 2026-11-10 session: demo-kb-001-impl (opencode ses_1)\n- 2026-11-11 note (hub): parked demo-kb-001-impl\n- 2026-11-12 session: demo-kb-001-fix (opencode ses_2)"
            }
        }"#;

        let note = parse_card_note(card_show).unwrap();

        let logged: Vec<(&str, &str)> = note
            .logged_sessions
            .iter()
            .map(|logged| (logged.name.as_str(), logged.session_id.as_str()))
            .collect();
        assert_eq!(
            logged,
            [("demo-kb-001-impl", "ses_1"), ("demo-kb-001-fix", "ses_2")]
        );
    }

    /// The timeline prints these lines by day. A line with no date, such
    /// as one a person typed, has no place in time order and is left out.
    #[test]
    fn parse_card_note_keeps_dated_log_lines() {
        let card_show = r#"{
            "sections": {
                "Log": "- 2026-11-10 todo: by the user\n- no date here\n- 2026-11-12 note (hub): next: review PR #498"
            }
        }"#;

        let note = parse_card_note(card_show).unwrap();

        let lines: Vec<(String, &str)> = note
            .log
            .iter()
            .map(|line| (line.day.to_string(), line.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                ("2026-11-10".to_owned(), "todo: by the user"),
                ("2026-11-12".to_owned(), "note (hub): next: review PR #498"),
            ]
        );
    }

    /// A pause note that outlived a move to active would make `hub start`
    /// refuse a card whose work has resumed.
    #[test]
    fn parse_card_note_active_move_clears_pause() {
        let resumed = r#"{
            "sections": {
                "Log": "- 2026-11-10 todo: by worker-1. paused; handoff /h/one.md\n- 2026-11-11 active: by demo-hub"
            }
        }"#;

        let note = parse_card_note(resumed).unwrap();

        assert_eq!(note.paused_handoff, None);
    }

    /// `hub start` must name the newest pause note's handoff in any letter
    /// case, or the hub resumes the card from a stale handoff.
    #[test]
    fn parse_card_note_uses_newest_pause_note() {
        let paused_again = r#"{
            "sections": {
                "Log": "- 2026-11-10 todo: by worker-1. paused; handoff /h/one.md\n- 2026-11-11 note (worker-2): Paused; handoff /h/two.md\n- 2026-11-12 draft: by user for the user\n- 2026-11-12 todo: by user for the user"
            }
        }"#;

        let note = parse_card_note(paused_again).unwrap();

        assert_eq!(note.paused_handoff.as_deref(), Some("/h/two.md"));
    }

    /// Session lifecycles, the question list and each todo card's
    /// readiness all come from this one call. A fact read wrong marks a
    /// waiting card ready or sends an answer to another question. A card
    /// in a stage this hub does not know must not fail the list.
    #[test]
    fn parse_card_list_reads_each_card_field() {
        let card_list = r#"[
            {
                "key": "DEMO-KB-004",
                "stage": "active",
                "project": "Demo",
                "title": "Fix the docs",
                "has_criteria": true,
                "first_criterion": "The docs build",
                "depends_on": ["DEMO-KB-002"],
                "sessions": ["opencode ses_1"],
                "open_questions": [
                    {"number": 3, "asked": "2026-11-25", "text": "Deploy tonight?", "lines": ["- A. Yes"]},
                    {"number": 4, "asked": null, "text": "Which bucket?", "lines": []}
                ]
            },
            {"key": "DEMO-KB-007", "stage": "parked", "project": "Ops", "title": "Retry"}
        ]"#;

        let cards = parse_card_list(card_list).unwrap();

        assert_eq!(
            cards,
            [ListedCard {
                key: "DEMO-KB-004".parse().unwrap(),
                stage: Stage::Active,
                project: "Demo".to_owned(),
                title: "Fix the docs".to_owned(),
                sessions: vec!["ses_1".to_owned()],
                open_questions: vec![
                    OpenItem {
                        number: 3,
                        asked: Some("2026-11-25".parse().unwrap()),
                        text: "Deploy tonight?".to_owned(),
                        lines: vec!["- A. Yes".to_owned()],
                    },
                    OpenItem {
                        number: 4,
                        asked: None,
                        text: "Which bucket?".to_owned(),
                        lines: Vec::new(),
                    },
                ],
                has_criteria: true,
                first_criterion: "The docs build".to_owned(),
                depends_on: vec!["DEMO-KB-002".to_owned()],
                merge_wait: None,
            }]
        );
    }

    /// `run_next` tells the hub that a merge left a card open from this
    /// field. `card` writes it empty for every other card, and an empty
    /// reason read as a wait would print a line for each card on the
    /// board.
    #[test]
    fn parse_card_list_reads_merge_wait() {
        let card_list = r#"[
            {"key": "DEMO-KB-004", "stage": "active", "merge_wait": "2 unticked in Acceptance Criteria"},
            {"key": "DEMO-KB-007", "stage": "active", "merge_wait": ""}
        ]"#;

        let cards = parse_card_list(card_list).unwrap();

        let waits: Vec<Option<&str>> = cards
            .iter()
            .map(|card| card.merge_wait.as_deref())
            .collect();
        assert_eq!(waits, [Some("2 unticked in Acceptance Criteria"), None]);
    }
}
