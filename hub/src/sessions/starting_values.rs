//! Starts a session in a new Herdr tab or workspace. The session is
//! a worker, the next hub or a session review. It also builds the
//! session's title and its first prompt, which names the session's
//! handoff file. Read `start_session` first.

use std::fs;
use std::path::Path;

use crate::external::herdr::{AgentStart, NewPlace, PlaceIds};
use crate::external::programs::{ProgramName, ProgramStart, StartRequest};
use crate::shared::run_folder::RunFolder;
use crate::shared::{HubError, Tools};

/// The words after the agent name in a session's title end within
/// this many characters, unless the first word alone is longer. It
/// keeps most card titles whole.
const TOPIC_LIMIT: usize = 48;

/// Where `start_session` opens a session.
pub(crate) enum SessionPlace {
    /// A new tab, named after the session, in the workspace with this
    /// ID.
    Tab { workspace_id: String },
    /// A new workspace with this label.
    Workspace { label: String },
}

/// Starts a session of `program` in a new tab or workspace, with
/// `HUB_RUN` set in the pane, so the session's `hub` commands need no
/// `--run`. Returns the IDs Herdr gave the new place.
///
/// # Errors
///
/// `HubError::Program` when the program cannot build this start, before
/// any tab opens. `HubError::Herdr` when Herdr fails, which can leave
/// an empty tab or workspace.
pub(crate) fn start_session(
    tools: &Tools<'_>,
    program: ProgramName,
    place: &SessionPlace,
    name: &str,
    request: &StartRequest,
    run: &RunFolder,
    cwd: &Path,
) -> Result<PlaceIds, HubError> {
    let program_start = tools.programs.get(program).build_start(request)?;
    start_program_in_place(tools, program_start, place, name, run, cwd)
}

/// Opens a new tab or workspace with `HUB_RUN` set and starts
/// `program_start` in its root pane, for a program such as `agy` that
/// `Programs` has no adapter for. Returns the IDs Herdr gave the new
/// place.
///
/// # Errors
///
/// `HubError::Herdr` when Herdr fails, which can leave an empty tab or
/// workspace.
pub(crate) fn start_program_in_place(
    tools: &Tools<'_>,
    program_start: ProgramStart,
    place: &SessionPlace,
    name: &str,
    run: &RunFolder,
    cwd: &Path,
) -> Result<PlaceIds, HubError> {
    let env = vec![("HUB_RUN".to_owned(), run.path().display().to_string())];
    let ids = match place {
        SessionPlace::Tab { workspace_id } => {
            let tab = NewPlace {
                label: name.to_owned(),
                cwd: cwd.to_owned(),
                env,
            };
            tools.herdr.create_tab(workspace_id, &tab)?
        }
        SessionPlace::Workspace { label } => {
            let workspace = NewPlace {
                label: label.clone(),
                cwd: cwd.to_owned(),
                env,
            };
            tools.herdr.create_workspace(&workspace)?
        }
    };
    let start = AgentStart {
        name: name.to_owned(),
        pane_id: ids.root_pane_id.clone(),
        kind: program_start.kind,
        args: program_start.args,
    };
    tools.herdr.start_agent(&start)?;
    Ok(ids)
}

/// Returns the first prompt of a session started from `handoff`.
pub(crate) fn make_handoff_prompt(handoff: &Path) -> String {
    format!(
        "Read the handoff at {} and follow it. Load each skill it names when it says.",
        handoff.display()
    )
}

/// Returns the title of the session `name` for its program's session
/// list, the name and then the start of `topic`, such as
/// `demo-kb-007-impl Retry failed uploads`. The name comes first, so a
/// search for it finds the session and a narrow list cuts off only the
/// topic. The topic ends at its last whole word within `TOPIC_LIMIT`
/// characters, and an empty topic gives the name alone. A control
/// character ends a word as a space does, since Herdr refuses to start
/// a program with one in an argument.
pub(crate) fn make_session_title(name: &str, topic: &str) -> String {
    let is_gap = |character: char| character.is_whitespace() || character.is_control();
    let mut short = String::new();
    for word in topic.split(is_gap).filter(|word| !word.is_empty()) {
        let is_first_word = short.is_empty();
        let fits = short.chars().count() + 1 + word.chars().count() <= TOPIC_LIMIT;
        if is_first_word {
            // Kept even over the limit, so a topic never loses its only word.
            short.push_str(word);
        } else if fits {
            short.push(' ');
            short.push_str(word);
        } else {
            break;
        }
    }
    let short = short.trim_end_matches([',', ';', ':']);
    if short.is_empty() {
        name.to_owned()
    } else {
        format!("{name} {short}")
    }
}

/// Returns the words of the first `# ` heading of `handoff` without a
/// leading `Handoff:`, such as `build it` for `# Handoff: build it`.
/// Returns an empty string when the file has no such heading. A file
/// that cannot be read gives an empty string too, since a missing
/// title must not stop a session from starting.
pub(crate) fn read_handoff_topic(handoff: &Path) -> String {
    let text = fs::read_to_string(handoff).unwrap_or_default();
    let heading = text
        .lines()
        .find_map(|line| line.strip_prefix("# "))
        .unwrap_or_default();
    let topic = heading.strip_prefix("Handoff:").unwrap_or(heading);
    topic.trim().to_owned()
}
