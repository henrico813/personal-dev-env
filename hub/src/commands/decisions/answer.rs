//! Reads the flags of `hub answer`.

use crate::commands::cli::parse_question_number;
use crate::commands::invocation::Invocation;
use crate::decisions::asking::{self, WaitReply};
use crate::external::cards::CardKey;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct AnswerArgs {
    /// Q2 ANSWER, P2 ANSWER, KEY Q3 ANSWER,
    /// or ANSWER with --wait
    #[arg(num_args = 1..=3, value_name = "VALUES")]
    pub values: Vec<String>,
    /// A session question's wait ID,
    /// such as sq:7
    ///
    /// The answer is logged before the wait is removed, so no answer
    /// is lost when the second step fails. It needs no Herdr, so it
    /// works once the session is gone, and it sends the session
    /// nothing.
    #[arg(long, value_name = "ID")]
    pub wait: Option<String>,
    /// End the --wait question with no
    /// answer, for this reason
    #[arg(long, value_name = "REASON", requires = "wait")]
    pub drop: Option<String>,
}

pub fn run(args: &AnswerArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let now = &invocation.now;
    if let Some(id) = &args.wait {
        let answer = read_wait_reply(&args.values, args.drop.as_deref())?;
        return asking::run_answer_wait(tools, id, answer, now);
    }
    match read_answer_values(&args.values)? {
        (AnswerTarget::Question(number), answer) => {
            asking::run_answer_number(tools, number, answer, now)
        }
        (AnswerTarget::Pick(number), answer) => asking::run_answer_pick(tools, number, answer, now),
        (AnswerTarget::CardItem(key, number), answer) => {
            asking::run_answer(tools, &key, number, answer, now)
        }
    }
}

/// The item `hub answer` answers, by the number the user or agent gave.
#[derive(Debug, PartialEq, Eq)]
enum AnswerTarget {
    /// A question number from `hub waiting`, such as `Q2`.
    Question(u32),
    /// A pick number from `hub picks`, such as `P2`.
    Pick(u32),
    /// A card's own item number, such as `DEMO-KB-007 Q3`.
    CardItem(CardKey, u32),
}

/// Splits `hub answer`'s values, `Q2 ANSWER`, `P2 ANSWER` or
/// `KEY Q3 ANSWER`, into the item they name and the answer.
///
/// # Errors
///
/// `HubError::Usage` for a bad number or card key.
fn read_answer_values(values: &[String]) -> Result<(AnswerTarget, &str), HubError> {
    match values {
        [number, answer] if number.starts_with(['P', 'p']) => {
            let number = parse_pick_number(number).map_err(HubError::Usage)?;
            Ok((AnswerTarget::Pick(number), answer))
        }
        [number, answer] => {
            let number = parse_question_number(number).map_err(HubError::Usage)?;
            Ok((AnswerTarget::Question(number), answer))
        }
        [key, number, answer] => {
            let key = key.parse().map_err(HubError::Usage)?;
            let number = parse_question_number(number).map_err(HubError::Usage)?;
            Ok((AnswerTarget::CardItem(key, number), answer))
        }
        _ => Err(HubError::Usage(
            "hub answer takes Q2 ANSWER, P2 ANSWER or KEY Q3 ANSWER".to_owned(),
        )),
    }
}

/// Reads a pick number, given as `P2` or `p2`.
fn parse_pick_number(text: &str) -> Result<u32, String> {
    let digits = text.strip_prefix(['P', 'p']).unwrap_or(text);
    match digits.parse::<u32>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(format!("'{text}' is not a P number, such as P2")),
    }
}

/// Reads the reply `hub answer --wait` takes, which is `ANSWER` or
/// `--drop REASON`, never both.
///
/// # Errors
///
/// `HubError::Usage` for both, neither, or more than one value.
fn read_wait_reply(values: &[String], drop_reason: Option<&str>) -> Result<WaitReply, HubError> {
    match (values, drop_reason) {
        ([answer], None) => Ok(WaitReply::Answer(answer.clone())),
        ([], Some(reason)) => Ok(WaitReply::Drop(reason.to_owned())),
        _ => Err(HubError::Usage(
            "hub answer --wait ID takes ANSWER, or --drop REASON".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user replies with the number as the hub lists it, such as
    /// `Q2` or `P2`, and agents still name a card's own number, such as
    /// `DEMO-KB-007 Q3`. Reading one form as another records the answer
    /// on the wrong item.
    #[test]
    fn read_answer_values_tells_forms_apart() {
        let numbered = ["q2".to_owned(), "A".to_owned()];
        let pick = ["p2".to_owned(), "A".to_owned()];
        let card = ["DEMO-KB-007".to_owned(), "3".to_owned(), "A".to_owned()];

        let key: CardKey = "DEMO-KB-007".parse().unwrap();
        assert_eq!(
            read_answer_values(&numbered).unwrap(),
            (AnswerTarget::Question(2), "A")
        );
        assert_eq!(
            read_answer_values(&pick).unwrap(),
            (AnswerTarget::Pick(2), "A")
        );
        assert_eq!(
            read_answer_values(&card).unwrap(),
            (AnswerTarget::CardItem(key, 3), "A")
        );
    }

    /// `hub answer --wait` logs an answer and a drop under different
    /// words. Reading one as the other tells the session its question
    /// was dropped when the user answered it.
    #[test]
    fn read_wait_reply_tells_answer_from_drop() {
        let answer = read_wait_reply(&["A".to_owned()], None).unwrap();
        let dropped = read_wait_reply(&[], Some("moot")).unwrap();

        assert!(matches!(answer, WaitReply::Answer(text) if text == "A"));
        assert!(matches!(dropped, WaitReply::Drop(reason) if reason == "moot"));
    }
}
