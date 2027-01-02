//! Reads the flags of `hub artifacts`.

use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};

use crate::commands::invocation::Invocation;
use crate::decisions::reading_list::{
    self, AddArtifactRequest, ArtifactDecisionKind, ArtifactSource, MAX_ARTIFACT_BYTES,
};
use crate::external::cards::CardKey;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct ArtifactsArgs {
    /// Include approved, rejected and done-card artifacts too
    #[arg(long)]
    pub all: bool,
    /// Print the artifacts as one JSON object
    #[arg(long)]
    pub json: bool,
    #[command(subcommand)]
    pub action: Option<ArtifactsAction>,
}

// `hub artifacts` alone lists waiting artifacts. Agents add or remove
// them, and regent records user decisions.
#[derive(clap::Subcommand)]
pub enum ArtifactsAction {
    /// Put a file or piped text in /artifacts
    ///
    /// Takes a text file path, or - (or no file) for standard input.
    /// Re-adding the same file, or the same stdin title from the same
    /// session, updates the artifact and makes it wait on review again.
    #[command(after_help = "Example: hub artifacts add plan.md \\\n  --kind plan")]
    Add {
        /// Path to a UTF-8 text file, or - for standard input
        file: Option<PathBuf>,
        /// Short title shown in /artifacts; defaults to the file name
        #[arg(long)]
        title: Option<String>,
        /// Short kind label such as plan, diff, pr, card, doc or text
        #[arg(long)]
        kind: Option<String>,
        /// Card key, such as DEMO-12; defaults from session or title
        #[arg(long)]
        card: Option<CardKey>,
    },
    /// Print an artifact's text to standard output
    ///
    /// Reads the file or stored stdin body of ID and prints its lines.
    /// Run it when a review comment names a stored artifact ID.
    #[command(after_help = "Example: hub artifacts show a1")]
    Show {
        /// The artifact ID, such as a1
        id: String,
    },
    /// Record an approval or rejection on an artifact
    ///
    /// Saves the decision under artifacts.lock so concurrent hubs never
    /// overwrite each other. A rejection records the file's change time
    /// so a later edit brings the artifact back to waiting.
    #[command(after_help = "Example: hub artifacts decide a1 \\\n  approved")]
    Decide {
        /// The artifact ID, such as a1
        id: String,
        /// The user's decision
        decision: ArtifactDecisionKind,
        /// File change time in milliseconds since 1970, or live mtime
        #[arg(long)]
        modified_ms: Option<i64>,
    },
    /// Drop an artifact from the store
    ///
    /// Drops ID from artifacts.json and deletes its stored body file if
    /// hub created one from standard input. Referenced files stay.
    #[command(after_help = "Example: hub artifacts remove a1")]
    Remove {
        /// The artifact ID, such as a1
        id: String,
    },
}

pub fn run(args: &ArtifactsArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    match &args.action {
        None => reading_list::run_list_artifacts(tools, args.all, args.json),
        Some(ArtifactsAction::Add {
            file,
            title,
            kind,
            card,
        }) => {
            let source = read_artifact_source(invocation, file.as_deref(), title.as_deref())?;
            let request = AddArtifactRequest {
                source,
                title: title.clone(),
                kind: kind.clone(),
                card: card.clone(),
            };
            reading_list::run_add_artifact(tools, &request, &invocation.now)
        }
        Some(ArtifactsAction::Show { id }) => reading_list::run_show_artifact(tools, id),
        Some(ArtifactsAction::Decide {
            id,
            decision,
            modified_ms,
        }) => {
            reading_list::run_decide_artifact(tools, id, *decision, *modified_ms, &invocation.now)
        }
        Some(ArtifactsAction::Remove { id }) => reading_list::run_remove_artifact(tools, id),
    }
}

/// Resolves a file path (expanding a leading `~/`) or reads UTF-8 text
/// from standard input up to `MAX_ARTIFACT_BYTES`. Fails fast when stdin
/// lacks `--title` or has no piped input on a terminal.
fn read_artifact_source(
    invocation: &Invocation<'_>,
    file: Option<&Path>,
    title: Option<&str>,
) -> Result<ArtifactSource, HubError> {
    match file {
        Some(path) if path != Path::new("-") => Ok(ArtifactSource::File(expand_home_path(
            path,
            &invocation.home,
        ))),
        _ => {
            let has_title = title.is_some_and(|value| !value.trim().is_empty());
            if !has_title {
                return Err(HubError::Usage(
                    "pass --title when reading artifact text from standard input".to_owned(),
                ));
            }
            let is_interactive = file.is_none() && io::stdin().is_terminal();
            if is_interactive {
                return Err(HubError::Usage(
                    "pass a file path or pipe text to standard input".to_owned(),
                ));
            }
            let mut bytes = Vec::new();
            let limit = (MAX_ARTIFACT_BYTES + 1) as u64;
            (invocation.open_input)()
                .take(limit)
                .read_to_end(&mut bytes)
                .map_err(|source| HubError::File {
                    path: PathBuf::from("standard input"),
                    source,
                })?;
            if bytes.len() > MAX_ARTIFACT_BYTES {
                return Err(HubError::NotDone(
                    "artifact is over 2 MB; pass a smaller excerpt".to_owned(),
                ));
            }
            let text = String::from_utf8(bytes)
                .map_err(|_| HubError::NotDone("artifact is not plain UTF-8 text".to_owned()))?;
            Ok(ArtifactSource::Text(text))
        }
    }
}

/// Replaces a leading `~/` with `home`, leaving every other path alone.
fn expand_home_path(path: &Path, home: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    match raw.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => path.to_owned(),
    }
}
