//! Lists the test files of the layout commands, and holds the helpers
//! that tests in more than one file share.

mod desk;
mod flag;
mod gather;
mod go;
mod restore;
mod unflag;

use hub::external::herdr::{Agent, AgentStatus};
use hub::layout::needs_you::run_flag;
use hub::shared::AgentName;

use crate::common::{InMemoryHerdr, TestTools, make_agent, make_time_1830};

/// Herdr with one idle agent, `docs-fix`, in pane `w4:p2`.
pub fn make_flag_herdr() -> InMemoryHerdr {
    InMemoryHerdr {
        agents: vec![Agent {
            pane_id: "w4:p2".to_owned(),
            ..make_agent("docs-fix", AgentStatus::Idle)
        }],
        ..InMemoryHerdr::default()
    }
}

/// Doubles with the first front hub `kanban-hub-7`, while the user is
/// away. The hub has its place in the "go to" list already. `hub flag`
/// syncs the list after the mark, and that sync then writes nothing to
/// the hub's row.
pub fn make_tools_with_hub_while_away() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.herdr = make_flag_herdr();
    test_tools.herdr.agents.push(Agent {
        go_to: Some("1-hub-1".to_owned()),
        ..make_agent("kanban-hub-7", AgentStatus::Idle)
    });
    test_tools.save_away_sample("away.json");
    test_tools
}

/// Doubles with the idle agent `docs-fix` in pane `w4:p2`. No pane
/// runs the command, so each wait is saved by `unknown`.
pub fn make_tools_with_worker() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools.herdr = make_flag_herdr();
    test_tools
}

/// Flags `docs-fix` on this machine at 18:30, with the reason `why`
/// and no run folder.
pub fn set_worker_flag(test_tools: &TestTools, why: &str) {
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_flag(&test_tools.tools(), Some(&name), why, true, None, &now).unwrap();
}
