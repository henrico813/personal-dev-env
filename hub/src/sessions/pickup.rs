//! Keeps the user's ordered queue of todo cards to start.
//! This pickup queue lives in `hub/pickup-queue.json` under the state
//! folder, and this file also runs the subcommands of `hub queue`.
//! Read `read_pickup_queue` and `edit_pickup_queue` first. Every
//! change goes through `edit_pickup_queue`, which holds the file's
//! lock from its read to its write and keeps each card queued after
//! its caller's `card list` began, so two hubs never drop each other's
//! change.

use std::fs;
use std::io;
use std::path::Path;

use jiff::civil::Date;
use jiff::{Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use super::starting::{Role, find_open_dependency, read_startable_card};
use crate::decisions::waits::log_user_command;
use crate::external::cards::{CardKey, ListedCard, Stage};
use crate::shared::run_folder::{take_file_lock, write_file_whole};
use crate::shared::{HubError, Outcome, Tools, format_span};

const QUEUE_FILE: &str = "hub/pickup-queue.json";

const QUEUE_LOCK: &str = "hub/pickup-queue.json.lock";

/// The most automatic starts a day.
pub(crate) const MAX_STARTS_PER_DAY: u32 = 10;

/// Whether queued cards may start. The queue is never on by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum QueueState {
    #[default]
    Paused,
    Active,
}

impl QueueState {
    /// Returns the word the file and `hub board --json` use, such as `paused`.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            QueueState::Paused => "paused",
            QueueState::Active => "active",
        }
    }
}

/// One queued card, with the hash of the text the user approved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct QueueItem {
    pub key: CardKey,
    pub criteria_sha256: String,
    pub approved_at: Timestamp,
}

/// How an automatic start ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LaunchResult {
    Pending,
    Ok,
    Failed,
}

/// One automatic start of a queued card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Launch {
    pub key: CardKey,
    pub session: Option<String>,
    pub started_at: Timestamp,
    pub result: LaunchResult,
}

/// What `pickup-queue.json` holds. A missing file reads as paused and
/// empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PickupQueue {
    pub state: QueueState,
    /// In the user's order, so `items[0]` is `q1`.
    pub items: Vec<QueueItem>,
    /// Recent automatic starts, oldest first.
    pub launches: Vec<Launch>,
    /// The automatic starts on `day`.
    pub starts_today: u32,
    /// The local date `starts_today` counts, or `None` before the
    /// first start.
    pub day: Option<Date>,
}

/// Reads the queue. A missing file is an empty, paused queue.
///
/// # Errors
///
/// `HubError::File` for a file that cannot be read or parsed, so an
/// edit never replaces a broken file with an empty queue.
pub(crate) fn read_pickup_queue(state_folder: &Path) -> Result<PickupQueue, HubError> {
    let path = state_folder.join(QUEUE_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(PickupQueue::default());
        }
        Err(source) => return Err(HubError::File { path, source }),
    };
    serde_json::from_str(&text).map_err(|error| HubError::File {
        path,
        source: error.into(),
    })
}

/// Takes the queue file's lock, reads the queue, drops the items that
/// `cards` lists outside todo, runs `change` and writes the result.
/// `cards` is what `card list` gave before the lock, so the lock is
/// never held across a `card` call, and an empty list drops nothing.
/// `listed_from` is a time at or before the start of that `card list`,
/// such as the command's start. An error from `change` writes nothing.
///
/// # Errors
///
/// `HubError::File` when the lock, the read or the write fails, and
/// every error of `change`.
pub(crate) fn edit_pickup_queue<T>(
    state_folder: &Path,
    cards: &[ListedCard],
    listed_from: Timestamp,
    change: impl FnOnce(&mut PickupQueue) -> Result<T, HubError>,
) -> Result<T, HubError> {
    let hub_folder = state_folder.join("hub");
    fs::create_dir_all(&hub_folder).map_err(|source| HubError::File {
        path: hub_folder,
        source,
    })?;
    // Named `_lock`, not `_`, so the lock lasts until the return.
    let _lock = take_file_lock(&state_folder.join(QUEUE_LOCK))?;
    let mut queue = read_pickup_queue(state_folder)?;
    drop_items_left_todo(&mut queue, cards, listed_from);
    let result = change(&mut queue)?;
    let path = state_folder.join(QUEUE_FILE);
    let text = serde_json::to_string_pretty(&queue).map_err(|error| HubError::File {
        path: path.clone(),
        source: error.into(),
    })?;
    write_file_whole(&path, &text)?;
    Ok(result)
}

/// Drops each item whose card `cards` lists in a stage other than todo,
/// since that card can no longer start. A card missing from `cards`
/// stays, so a short or stale `card list` never empties the queue. A
/// card whose criteria changed or that waits on another card stays too.
/// An item approved at or after `listed_from` stays, since a list that
/// began before the approval can show the card's old stage.
pub(crate) fn drop_items_left_todo(
    queue: &mut PickupQueue,
    cards: &[ListedCard],
    listed_from: Timestamp,
) {
    let has_left_todo = |item: &QueueItem| {
        let listed = cards.iter().find(|card| card.key == item.key);
        let listed_outside_todo = listed.is_some_and(|card| card.stage != Stage::Todo);
        let queued_before_list = item.approved_at < listed_from;
        listed_outside_todo && queued_before_list
    };
    queue.items.retain(|item| !has_left_todo(item));
}

/// Where `hub queue move` puts a card.
#[derive(Clone, Copy, Debug)]
pub enum QueuePlace {
    Up,
    Down,
    /// A place counted from 1, as in `q1`. A place past the end is the
    /// last one.
    To(usize),
}

/// Queues KEY last with the hash of its criteria, and prints
/// `queued KEY as qN`. Queuing a queued card again saves its new hash
/// in the same place, which is how the user approves changed criteria.
/// `now` is the command's start, before its `card list`, and
/// `read_clock` gives the time that list returned, which `approved_at`
/// saves. Outside tests it is `Timestamp::now`. The wait log gets the
/// command first, so a refused try is logged too.
///
/// # Errors
///
/// `HubError::File` when the wait log cannot be written; the queue is
/// then unchanged. `HubError::NotDone` with the line `hub start` prints
/// for a card it would refuse, and for a card `card list` gives no
/// hash. Every error of `edit_pickup_queue`.
pub fn run_queue_add(
    tools: &Tools<'_>,
    key: &CardKey,
    now: &Zoned,
    read_clock: fn() -> Timestamp,
) -> Result<Outcome, HubError> {
    let command = format!("hub queue add {}", key.as_str());
    log_user_command(tools, key.as_str(), &command, now.timestamp())?;
    let cards = tools.cards.list_cards()?;
    let approved_at = read_clock();
    let listed = read_startable_card(tools, &cards, key, Role::Impl)?.listed;
    let hash = listed.criteria_sha256.clone();
    if hash.is_empty() {
        let refusal = format!("{} no criteria hash: update the card program", key.as_str());
        return Err(HubError::NotDone(refusal));
    }
    let line = edit_pickup_queue(tools.state_folder, &cards, now.timestamp(), |queue| {
        let items = &mut queue.items;
        if let Some(place) = items.iter().position(|item| item.key == *key) {
            let item = &mut items[place];
            if item.criteria_sha256 == hash {
                return Ok(format!("{} already queued as q{}", key.as_str(), place + 1));
            }
            item.criteria_sha256 = hash;
            item.approved_at = approved_at;
            return Ok(format!("queued {} as q{}", key.as_str(), place + 1));
        }
        items.push(QueueItem {
            key: key.clone(),
            criteria_sha256: hash,
            approved_at,
        });
        Ok(format!("queued {} as q{}", key.as_str(), items.len()))
    })?;
    Ok(Outcome::from_line(line))
}

/// Takes KEY off the queue and prints `removed KEY`.
///
/// # Errors
///
/// `HubError::NotDone` with `KEY not queued`, and every error of
/// `edit_pickup_queue`.
pub fn run_queue_remove(
    tools: &Tools<'_>,
    key: &CardKey,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let cards = tools.cards.list_cards()?;
    edit_pickup_queue(tools.state_folder, &cards, now.timestamp(), |queue| {
        let place = find_queued_place(queue, key)?;
        queue.items.remove(place);
        Ok(Outcome::from_line(format!("removed {}", key.as_str())))
    })
}

/// Moves KEY to `place` and prints `moved KEY to qN`.
///
/// # Errors
///
/// `HubError::NotDone` with `KEY not queued`, and every error of
/// `edit_pickup_queue`.
pub fn run_queue_move(
    tools: &Tools<'_>,
    key: &CardKey,
    place: QueuePlace,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let cards = tools.cards.list_cards()?;
    edit_pickup_queue(tools.state_folder, &cards, now.timestamp(), |queue| {
        let from = find_queued_place(queue, key)?;
        let last = queue.items.len() - 1;
        let to = match place {
            QueuePlace::Up => from.saturating_sub(1),
            QueuePlace::Down => (from + 1).min(last),
            QueuePlace::To(number) => number.saturating_sub(1).min(last),
        };
        let item = queue.items.remove(from);
        queue.items.insert(to, item);
        Ok(Outcome::from_line(format!(
            "moved {} to q{}",
            key.as_str(),
            to + 1
        )))
    })
}

/// Prints the queue's state and today's starts, then one line per
/// item, such as `q1 DEMO-12 ready`, then one line per launch, such as
/// `DEMO-7 pending demo-7-impl 12m`. Items that left todo are not shown,
/// and a card that `card list` leaves out shows as `not listed`.
///
/// # Errors
///
/// `HubError::File` for a queue file that cannot be read, and the
/// errors of `card list`.
pub fn run_queue_list(tools: &Tools<'_>, now: &Zoned) -> Result<Outcome, HubError> {
    let cards = tools.cards.list_cards()?;
    let mut queue = read_pickup_queue(tools.state_folder)?;
    // `MAX` hides every card listed outside todo, even one queued while this list ran.
    drop_items_left_todo(&mut queue, &cards, Timestamp::MAX);
    let is_today = queue.day == Some(now.date());
    let starts_today = if is_today { queue.starts_today } else { 0 };
    let state = match queue.state {
        QueueState::Paused => "queue paused",
        QueueState::Active => "queue on",
    };
    let mut lines = vec![format!(
        "{state}, {starts_today} of {MAX_STARTS_PER_DAY} started today"
    )];
    for (place, item) in queue.items.iter().enumerate() {
        let listed = cards.iter().find(|card| card.key == item.key);
        let word = match listed {
            // A short or stale `card list` left the card out, so it keeps its place.
            None => "not listed".to_owned(),
            Some(listed) if listed.criteria_sha256 != item.criteria_sha256 => {
                "reapprove".to_owned()
            }
            Some(listed) => match find_open_dependency(&cards, listed) {
                Some(dependency) => format!("waits on {dependency}"),
                None => "ready".to_owned(),
            },
        };
        lines.push(format!("q{} {} {word}", place + 1, item.key.as_str()));
    }
    for launch in &queue.launches {
        let result = match launch.result {
            LaunchResult::Pending => "pending",
            LaunchResult::Ok => "ok",
            LaunchResult::Failed => "failed",
        };
        let session = launch.session.as_deref().unwrap_or("-");
        let age = format_span(now.timestamp().duration_since(launch.started_at));
        lines.push(format!("{} {result} {session} {age}", launch.key.as_str()));
    }
    Ok(Outcome { lines })
}

/// Turns the queue on and prints `queue on`. It drops the failed
/// launches first, so old failures do not pause it again. It reads no
/// card list, so it works when `card` fails. The wait log gets the
/// command first.
///
/// # Errors
///
/// `HubError::File` when the wait log cannot be written; the queue is
/// then unchanged. Every error of `edit_pickup_queue`.
pub fn run_queue_start(tools: &Tools<'_>, now: &Zoned) -> Result<Outcome, HubError> {
    log_user_command(tools, "queue", "hub queue start", now.timestamp())?;
    edit_pickup_queue(tools.state_folder, &[], Timestamp::MIN, |queue| {
        queue
            .launches
            .retain(|launch| launch.result != LaunchResult::Failed);
        queue.state = QueueState::Active;
        Ok(Outcome::from_line("queue on"))
    })
}

/// Turns the queue off and prints `queue paused`. Nothing queued starts
/// until `hub queue start`. It reads no card list, so the user can
/// pause when `card` fails.
///
/// # Errors
///
/// Every error of `edit_pickup_queue`.
pub fn run_queue_pause(tools: &Tools<'_>) -> Result<Outcome, HubError> {
    edit_pickup_queue(tools.state_folder, &[], Timestamp::MIN, |queue| {
        queue.state = QueueState::Paused;
        Ok(Outcome::from_line("queue paused"))
    })
}

/// Returns KEY's index in the queue.
///
/// # Errors
///
/// `HubError::NotDone` with `KEY not queued`.
fn find_queued_place(queue: &PickupQueue, key: &CardKey) -> Result<usize, HubError> {
    let place = queue.items.iter().position(|item| item.key == *key);
    place.ok_or_else(|| HubError::NotDone(format!("{} not queued", key.as_str())))
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::{PickupQueue, QueueItem, drop_items_left_todo};
    use crate::external::cards::{ListedCard, Stage};

    /// A `card list` row for KEY in STAGE, with no other facts.
    fn make_listed_card(key: &str, stage: Stage) -> ListedCard {
        ListedCard {
            key: key.parse().unwrap(),
            stage,
            project: String::new(),
            title: String::new(),
            sessions: Vec::new(),
            open_questions: Vec::new(),
            has_criteria: true,
            first_criterion: String::new(),
            depends_on: Vec::new(),
            merge_wait: None,
            criteria_sha256: "h1".to_owned(),
        }
    }

    /// A slow `card list` can show a card as draft after the user moved
    /// it to todo and queued it. Dropping it would lose that add with no
    /// message.
    #[test]
    fn drop_items_left_todo_keeps_newer_item() {
        let listed_from: Timestamp = "2026-11-11T22:14:00Z".parse().unwrap();
        let mut queue = PickupQueue {
            items: vec![QueueItem {
                key: "DEMO-9".parse().unwrap(),
                criteria_sha256: "h1".to_owned(),
                approved_at: "2026-11-11T22:14:03Z".parse().unwrap(),
            }],
            ..PickupQueue::default()
        };
        let cards = [make_listed_card("DEMO-9", Stage::Draft)];

        drop_items_left_todo(&mut queue, &cards, listed_from);

        let keys: Vec<&str> = queue.items.iter().map(|item| item.key.as_str()).collect();
        assert_eq!(keys, ["DEMO-9"]);
    }
}
