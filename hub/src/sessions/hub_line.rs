//! Reads the hub's own name, session and context. It reads them for
//! `hub status` and `hub next`. Read `read_hub_line` first.

use crate::external::programs::{ProgramName, SessionRef};
use crate::shared::Tools;

/// The hub's own name, session and context, for the first status line
/// and the end of each news line.
#[derive(Debug, Default)]
pub(crate) struct HubLine {
    pub name: Option<String>,
    /// The hub's session, with the program Herdr reports for its pane,
    /// else the one its ID's shape gives. `None` when Herdr knows no
    /// session there, or neither gives a program.
    pub session: Option<SessionRef>,
    pub context_tokens: Option<u64>,
    /// The hub's pane ID when Herdr gives that pane no name.
    pub unnamed_pane: Option<String>,
}

impl HubLine {
    /// Returns the warning for a hub pane with no name, such as
    /// `hub pane has no name -> herdr agent rename w1:p3 NAME`.
    pub(crate) fn format_pane_warning(&self) -> Option<String> {
        self.unnamed_pane
            .as_deref()
            .map(format_unnamed_pane_warning)
    }
}

/// Reads the hub's own agent and its context by its pane ID, so a pane
/// with no name still gives its context. Anything that fails leaves a
/// field `None`, so a news line still prints.
pub(crate) fn read_hub_line(tools: &Tools<'_>) -> HubLine {
    let Some(pane) = tools.own_pane else {
        return HubLine::default();
    };
    let Ok(agent) = tools.herdr.get_agent(pane) else {
        return HubLine::default();
    };
    // Herdr reports a starting pane's kind as unknown, so the ID's shape
    // names the program until Herdr detects it.
    let session = agent.session_id.and_then(|id| {
        let program =
            ProgramName::from_kind(&agent.kind).or_else(|| ProgramName::from_id_shape(&id))?;
        Some(SessionRef { program, id })
    });
    let context_tokens = session.as_ref().and_then(|session| {
        let program = tools.programs.get(session.program);
        program.read_context_tokens(&session.id).ok().flatten()
    });
    let named = !agent.name.is_empty();
    HubLine {
        name: named.then_some(agent.name),
        session,
        context_tokens,
        unnamed_pane: (!named).then(|| pane.to_owned()),
    }
}

pub(super) fn format_unnamed_pane_warning(pane: &str) -> String {
    format!("hub pane has no name -> herdr agent rename {pane} NAME")
}
