//! Reads the flags of `hub ask`.

use std::fs;
use std::path::Path;

use crate::commands::invocation::Invocation;
use crate::decisions::asking::{self, AskMode, WaitReason};
use crate::external::cards::CardKey;
use crate::shared::{AgentName, HubError, Outcome};

#[derive(clap::Args)]
pub struct AskArgs {
    /// KEY FILE, or FILE with --session
    #[arg(num_args = 1..=2, required = true, value_name = "VALUES")]
    pub values: Vec<String>,
    /// The session that asks a question
    /// no card can hold
    ///
    /// hub waiting lists the question in every hub on this PC until
    /// hub answer ends it. Until then the session is marked "needs
    /// you", as hub flag marks it.
    #[arg(long, value_name = "NAME", conflicts_with = "pick")]
    pub session: Option<AgentName>,
    /// Go on with the recommended choice until the user answers. While
    /// the user is here, it works only for a card on a live auto run's list
    ///
    /// An auto run is live while Herdr lists its hub. Its run list is
    /// the cards under ## Run in its approved.md.
    #[arg(long, conflicts_with = "wait")]
    pub pick: bool,
    /// Wait for the user even while they are away. REASON names what
    /// the question asks about and is kept on the card, so the
    /// question never becomes a pick
    ///
    /// Use it for a question the user must decide themselves.
    #[arg(long, value_name = "REASON")]
    pub wait: Option<WaitReason>,
}

pub fn run(args: &AskArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let (target, file) = read_ask_values(&args.values, args.session.as_ref())?;
    let text = fs::read_to_string(file).map_err(|source| HubError::File {
        path: file.to_path_buf(),
        source,
    })?;
    // clap refuses --pick with --wait, so at most one is set.
    let mode = match (args.pick, args.wait) {
        (true, _) => AskMode::Pick,
        (false, Some(reason)) => AskMode::Wait(reason),
        (false, None) => AskMode::PickWhileAway,
    };
    match target {
        AskTarget::Card(key) => asking::run_ask(tools, &key, &text, mode),
        AskTarget::Session(name) => asking::run_ask_session(
            tools,
            name,
            &text,
            invocation.hub_run.as_deref().map(Path::new),
            &invocation.now,
        ),
    }
}

/// Where `hub ask` saves a question.
#[derive(Debug)]
enum AskTarget<'a> {
    /// A card's Open Questions.
    Card(CardKey),
    /// The session waits file, as a question of this session.
    Session(&'a AgentName),
}

/// Splits `hub ask`'s values, `KEY FILE`, or `FILE` with `--session`,
/// into where the question goes and the question file.
///
/// # Errors
///
/// `HubError::Usage` for a bad card key, a key with `--session`, or
/// a file with neither.
fn read_ask_values<'a>(
    values: &'a [String],
    session: Option<&'a AgentName>,
) -> Result<(AskTarget<'a>, &'a Path), HubError> {
    match (values, session) {
        ([key, file], None) => {
            let key = key.parse().map_err(HubError::Usage)?;
            Ok((AskTarget::Card(key), Path::new(file)))
        }
        ([file], Some(name)) => Ok((AskTarget::Session(name), Path::new(file))),
        _ => Err(HubError::Usage(
            "hub ask takes KEY FILE, or --session NAME FILE".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A worker runs `hub ask KEY FILE`, and a hub runs
    /// `hub ask --session NAME FILE`. Reading one form as the other, or
    /// the two values in the wrong order, files the question in the
    /// wrong place.
    #[test]
    fn read_ask_values_tells_forms_apart() {
        let card = ["DEMO-KB-007".to_owned(), "card.md".to_owned()];
        let session = ["session.md".to_owned()];
        let key: CardKey = "DEMO-KB-007".parse().unwrap();
        let name: AgentName = "docs-fix".parse().unwrap();

        let (card_target, card_file) = read_ask_values(&card, None).unwrap();
        let (session_target, session_file) = read_ask_values(&session, Some(&name)).unwrap();

        assert!(matches!(card_target, AskTarget::Card(found) if found == key));
        assert_eq!(card_file, Path::new("card.md"));
        assert!(
            matches!(session_target, AskTarget::Session(found) if found.as_str() == "docs-fix")
        );
        assert_eq!(session_file, Path::new("session.md"));
    }
}
