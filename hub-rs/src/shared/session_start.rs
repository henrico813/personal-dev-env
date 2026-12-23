//! Starts a worker, the next hub or a session review in a new Herdr
//! tab or workspace, and builds its first prompt, which names the
//! session's handoff file. Read `start_session` first.

use std::path::Path;

use super::run_folder::RunFolder;
use super::{HubError, Tools};
use crate::external::herdr::{AgentStart, NewPlace, PlaceIds};
use crate::external::programs::{ProgramName, StartRequest};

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
