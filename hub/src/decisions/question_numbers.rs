//! Keeps the question numbers and the pick numbers. Q1 to Q9 are in
//! `questions.json` and P1 to P9 in `picks.json`, both in the state folder,
//! so every hub on this PC shows the same number for an item. Only `hub
//! waiting` and `hub picks` give numbers out, through
//! `give_and_save_numbers`.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::decisions::questions::OpenQuestion;
use crate::decisions::waits::SessionWait;
use crate::external::cards::CardKey;
use crate::shared::HubError;
use crate::shared::run_folder::{take_file_lock, write_file_whole};

/// The highest Q or P number, so each reply key has one digit.
const MAX_NUMBER: u8 = 9;

/// Which numbers a batch file holds.
#[derive(Clone, Copy)]
pub(crate) enum NumberFile {
    /// `questions.json`, for Q1 to Q9.
    Questions,
    /// `picks.json`, for P1 to P9.
    Picks,
}

impl NumberFile {
    fn to_file_name(self) -> &'static str {
        match self {
            NumberFile::Questions => "questions.json",
            NumberFile::Picks => "picks.json",
        }
    }
}

/// What a number names. The file keeps a card item as `key` and
/// `card_number` and a session question as `wait_id`, with no field
/// that says which, so an entry saved before session questions had
/// numbers still reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum NumberedItem {
    /// A question or a pick on a card.
    CardItem {
        key: CardKey,
        /// The card number, the one `card` gave the item, which `hub answer` records on.
        card_number: u32,
    },
    /// A question no card holds.
    SessionQuestion {
        /// The ID of its session wait, such as `sq:7`.
        wait_id: String,
    },
}

/// One number of the open batch, given to one item.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct NumberEntry {
    /// 1 to 9.
    pub number: u8,
    #[serde(flatten)]
    pub item: NumberedItem,
    /// The title the user saw. An item whose title changed counts as
    /// another item, so a reply never lands on unseen text.
    pub title: String,
}

impl NumberEntry {
    /// Returns whether this number was given to `item` under `title`.
    fn is_given_to(&self, item: &NumberedItem, title: &str) -> bool {
        self.item == *item && self.title == title
    }
}

/// Returns what a number entry keeps for the card item `question`.
fn make_card_item(question: &OpenQuestion) -> NumberedItem {
    NumberedItem::CardItem {
        key: question.key.clone(),
        card_number: question.number,
    }
}

/// Returns what a number entry keeps for the session question `wait`.
fn make_session_question_item(wait: &SessionWait) -> NumberedItem {
    NumberedItem::SessionQuestion {
        wait_id: wait.id.clone(),
    }
}

/// The items that hold numbers, number 1 first. The batch ends when none
/// of them is open any more.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Batch {
    pub numbers: Vec<NumberEntry>,
}

impl Batch {
    /// Ends the batch when none of its items is in `open`. Then gives the
    /// next number to each item in `open` that has none, in list order,
    /// up to 9. The rest get a number once the batch ends. A number freed
    /// by an answer is not given again until the batch ends, so a reply
    /// to an older message still names one item. Each entry of `open`
    /// pairs an open item with its title.
    fn give_numbers(&mut self, open: &[(NumberedItem, &str)]) {
        let is_settled = |entry: &NumberEntry| {
            !open
                .iter()
                .any(|(item, title)| entry.is_given_to(item, title))
        };
        if self.numbers.iter().all(is_settled) {
            self.numbers.clear();
        }
        for (item, title) in open {
            if self.find_item(item, title).is_some() {
                continue;
            }
            let highest = self.numbers.iter().map(|entry| entry.number).max();
            let next = highest.unwrap_or(0) + 1;
            if next > MAX_NUMBER {
                return;
            }
            self.numbers.push(NumberEntry {
                number: next,
                item: item.clone(),
                title: (*title).to_owned(),
            });
        }
    }

    /// Returns the entry that holds number `number`, if any.
    pub(crate) fn find_number(&self, number: u32) -> Option<&NumberEntry> {
        self.numbers
            .iter()
            .find(|entry| u32::from(entry.number) == number)
    }

    /// Returns the entry given to the card item `question`, if any.
    pub(crate) fn find_card_question(&self, question: &OpenQuestion) -> Option<&NumberEntry> {
        self.find_item(&make_card_item(question), &question.title)
    }

    /// Returns the entry given to the session question `wait`, if any.
    pub(crate) fn find_session_question(&self, wait: &SessionWait) -> Option<&NumberEntry> {
        self.find_item(&make_session_question_item(wait), &wait.text)
    }

    /// Returns the entry given to `item` under `title`, if any.
    fn find_item(&self, item: &NumberedItem, title: &str) -> Option<&NumberEntry> {
        self.numbers
            .iter()
            .find(|entry| entry.is_given_to(item, title))
    }
}

/// Reads the batch from the file that `file` names, in `state_folder`.
/// A missing file is an empty batch. A reader needs no lock, since a write
/// replaces the file by a rename.
///
/// # Errors
///
/// `HubError::File` when the file cannot be read or is not a batch.
pub(crate) fn read_batch(state_folder: &Path, file: NumberFile) -> Result<Batch, HubError> {
    let path = state_folder.join(file.to_file_name());
    let wrap_io_error = |source| HubError::File {
        path: path.clone(),
        source,
    };
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| wrap_io_error(error.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Batch::default()),
        Err(error) => Err(wrap_io_error(error)),
    }
}

/// Gives numbers to the card items in `open`, then to
/// `session_questions`, as `Batch::give_numbers` says, and saves
/// the batch in `file`. It holds the file's lock, such as
/// `picks.json.lock`, from the read to the rename, so two hubs never
/// give one number to two items.
///
/// # Errors
///
/// `HubError::File`, with the batch file unchanged.
pub(crate) fn give_and_save_numbers(
    state_folder: &Path,
    file: NumberFile,
    open: &[OpenQuestion],
    session_questions: &[SessionWait],
) -> Result<Batch, HubError> {
    let path = state_folder.join(file.to_file_name());
    // The lock lasts until `_lock` drops at the end of this function.
    let _lock = take_file_lock(&state_folder.join(format!("{}.lock", file.to_file_name())))?;
    let mut batch = read_batch(state_folder, file)?;
    let card_items = open
        .iter()
        .map(|question| (make_card_item(question), question.title.as_str()));
    let session_items = session_questions
        .iter()
        .map(|wait| (make_session_question_item(wait), wait.text.as_str()));
    let items: Vec<(NumberedItem, &str)> = card_items.chain(session_items).collect();
    batch.give_numbers(&items);
    let text = serde_json::to_string_pretty(&batch).map_err(|error| HubError::File {
        path: path.clone(),
        source: error.into(),
    })?;
    write_file_whole(&path, &text)?;
    Ok(batch)
}
