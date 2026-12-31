//! Tells whether closing a tab loses nothing. Read
//! `is_tab_still_free` first, which the tidy pass and `hub park` call
//! just before a tab closes.

use std::collections::BTreeSet;

use crate::external::herdr::{Herdr, Pane};
use crate::external::processes;
use crate::shared::{HubError, Tools};

/// Reads a tab's panes again just before it closes, and tells whether
/// closing it still loses nothing. That holds when the tab has the
/// same panes it had in `planned`, each agent pane is still an agent
/// and each shell still a shell, none is focused or the hub's own, and
/// each plain shell still runs nothing.
///
/// # Errors
///
/// When Herdr cannot list the panes.
pub(crate) fn is_tab_still_free(
    tools: &Tools<'_>,
    tab_id: &str,
    planned: &[Pane],
) -> Result<bool, HubError> {
    let (panes, quiet_shells) = read_tab_panes(tools, tab_id)?;
    // A shell where the user has since started an agent now counts
    // as an agent pane, so the tab no longer matches the plan and
    // stays.
    let list_tab_panes = |list: &[Pane]| -> BTreeSet<(String, bool)> {
        list.iter()
            .filter(|pane| pane.tab_id == tab_id)
            .map(|pane| (pane.pane_id.clone(), pane.has_agent))
            .collect()
    };
    if list_tab_panes(&panes) != list_tab_panes(planned) {
        return Ok(false);
    }
    Ok(panes.iter().all(|pane| {
        tools.own_pane != Some(pane.pane_id.as_str())
            && !pane.focused
            && (pane.has_agent || quiet_shells.contains(&pane.pane_id))
    }))
}

/// Reads one tab's panes and the plain shells among them that run
/// nothing.
///
/// # Errors
///
/// When Herdr cannot list the panes.
pub(crate) fn read_tab_panes(
    tools: &Tools<'_>,
    tab_id: &str,
) -> Result<(Vec<Pane>, BTreeSet<String>), HubError> {
    let panes: Vec<Pane> = tools
        .herdr
        .list_panes()?
        .into_iter()
        .filter(|pane| pane.tab_id == tab_id)
        .collect();
    let quiet_shells = find_quiet_shells(tools.herdr, &panes, &BTreeSet::from([tab_id]));
    Ok((panes, quiet_shells))
}

/// Returns the plain shell panes in `tabs` that run nothing.
pub(super) fn find_quiet_shells(
    herdr: &dyn Herdr,
    panes: &[Pane],
    tabs: &BTreeSet<&str>,
) -> BTreeSet<String> {
    panes
        .iter()
        .filter(|pane| !pane.has_agent && tabs.contains(pane.tab_id.as_str()))
        .filter(|pane| is_shell_at_prompt(herdr, &pane.pane_id))
        .map(|pane| pane.pane_id.clone())
        .collect()
}

/// Tells whether a plain shell pane runs nothing, so closing its tab
/// loses nothing. Any error means it cannot tell, and returns false.
fn is_shell_at_prompt(herdr: &dyn Herdr, pane_id: &str) -> bool {
    let Ok(info) = herdr.read_process_info(pane_id) else {
        return false;
    };
    // A program in front of the shell, such as an editor, owns the
    // terminal's process group.
    info.foreground_group == info.shell_pid
        && processes::has_shell_jobs(info.shell_pid).is_ok_and(|has_jobs| !has_jobs)
}
