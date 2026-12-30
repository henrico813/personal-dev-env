//! Turns Herdr's JSON answers into the hub's types. `Agent` is one
//! such type. The parent module gets the answers from Herdr, so a
//! test can call a parser here with a sample answer and no running
//! Herdr.

use std::path::PathBuf;

use serde_json::Value;

use super::{
    Agent, AgentKind, AgentStatus, DeskBoard, GO_TO_TOKEN, HerdrCode, HerdrError, NEEDS_YOU,
    NEEDS_YOU_AWAY, Pane, PlaceIds, ProcessInfo, Workspace,
};

/// Returns the refusal in an answer's `error` object, or `None` when
/// the answer holds no error message.
pub(super) fn read_refusal(answer: &Value) -> Option<HerdrError> {
    let message = answer.pointer("/error/message")?.as_str()?;
    let code = match answer.pointer("/error/code").and_then(Value::as_str) {
        Some("agent_prompt_stalled") => HerdrCode::AgentPromptStalled,
        Some("timeout") => HerdrCode::Timeout,
        Some("agent_not_found") => HerdrCode::AgentNotFound,
        other => HerdrCode::Other(other.unwrap_or_default().to_owned()),
    };
    Some(HerdrError::Refused {
        code,
        message: message.to_owned(),
    })
}

/// Returns the `result` of an answer `herdr` printed.
pub(super) fn read_result(printed: &[u8]) -> Result<Value, HerdrError> {
    let mut answer: Value = serde_json::from_slice(printed)
        .map_err(|error| HerdrError::Failed(format!("Herdr's answer is not JSON: {error}")))?;
    match answer.get_mut("result") {
        Some(result) => Ok(result.take()),
        None => Err(HerdrError::Failed(
            "Herdr's answer has no result".to_owned(),
        )),
    }
}

/// Turns `agent list`'s result into agents. Leaves out panes where
/// Herdr found an agent nobody named, unless `keep_unnamed` is set.
pub(super) fn parse_agent_list(
    result: &Value,
    machine: Option<&str>,
    keep_unnamed: bool,
) -> Result<Vec<Agent>, HerdrError> {
    let raw_agents = result["agents"]
        .as_array()
        .ok_or_else(|| HerdrError::Failed("Herdr's agent list has no agents".to_owned()))?;
    raw_agents
        .iter()
        .filter(|raw| keep_unnamed || raw["name"].as_str().is_some_and(|name| !name.is_empty()))
        .map(|raw| parse_agent(raw, machine))
        .collect()
}

/// Turns one agent from Herdr's JSON into an `Agent` on `machine`,
/// with an empty name when Herdr gives none.
pub(super) fn parse_agent(raw: &Value, machine: Option<&str>) -> Result<Agent, HerdrError> {
    let status = match raw["agent_status"].as_str() {
        Some("working") => AgentStatus::Working,
        Some("idle") => AgentStatus::Idle,
        Some("done") => AgentStatus::Done,
        Some("blocked") => AgentStatus::Blocked,
        Some(_) => AgentStatus::Unknown,
        None => return Err(make_missing_field_error("agent_status")),
    };
    // Herdr lists a starting agent with `"agent": null`, or with no
    // `agent` field just after a tab opens or closes, until it detects
    // the program. Its state is then unknown, so a message for it waits.
    let (kind, status) = match raw.get("agent") {
        None | Some(Value::Null) => (AgentKind::Other(String::new()), AgentStatus::Unknown),
        _ => {
            let kind = match read_text(raw, "agent")?.as_str() {
                "opencode" => AgentKind::OpenCode,
                "pi" => AgentKind::Pi,
                "claude" => AgentKind::Claude,
                other => AgentKind::Other(other.to_owned()),
            };
            (kind, status)
        }
    };
    let status_word = raw["agent_status"].as_str().unwrap_or_default();
    let labels = &raw["state_labels"];
    let marked = is_mark_label(&labels[status_word]);
    let marked_on_idle_or_done = ["idle", "done"]
        .iter()
        .any(|state| is_mark_label(&labels[*state]));
    let mut folders: Vec<PathBuf> = ["cwd", "foreground_cwd"]
        .into_iter()
        .filter_map(|field| raw[field].as_str())
        .map(PathBuf::from)
        .collect();
    folders.dedup();
    // A pane can lose its name, as after the hub's OpenCode restarts
    // there. `agent get` then leaves out `name`, and `agent list` gives
    // null. `get_agent` still finds the pane by its ID.
    let name = match raw.get("name") {
        None | Some(Value::Null) => String::new(),
        _ => read_text(raw, "name")?,
    };
    Ok(Agent {
        name,
        status,
        kind,
        session_id: raw["agent_session"]["value"].as_str().map(str::to_owned),
        pane_id: read_text(raw, "pane_id")?,
        tab_id: read_text(raw, "tab_id")?,
        workspace_id: read_text(raw, "workspace_id")?,
        focused: raw["focused"]
            .as_bool()
            .ok_or_else(|| make_missing_field_error("focused"))?,
        marked,
        marked_on_idle_or_done,
        state_seq: raw["state_change_seq"]
            .as_u64()
            .ok_or_else(|| make_missing_field_error("state_change_seq"))?,
        folders,
        machine: machine.map(str::to_owned),
        go_to: raw["tokens"][GO_TO_TOKEN].as_str().map(str::to_owned),
    })
}

/// Tells whether a state's label is the mark, with or without `away`.
fn is_mark_label(label: &Value) -> bool {
    matches!(label.as_str(), Some(NEEDS_YOU | NEEDS_YOU_AWAY))
}

/// Turns `pane list`'s result into panes. A pane whose `agent` is null
/// is a plain shell.
pub(super) fn parse_pane_list(result: &Value) -> Result<Vec<Pane>, HerdrError> {
    let raw_panes = result["panes"]
        .as_array()
        .ok_or_else(|| HerdrError::Failed("Herdr's pane list has no panes".to_owned()))?;
    raw_panes
        .iter()
        .map(|raw| {
            Ok(Pane {
                pane_id: read_text(raw, "pane_id")?,
                tab_id: read_text(raw, "tab_id")?,
                focused: raw["focused"]
                    .as_bool()
                    .ok_or_else(|| make_missing_field_error("focused"))?,
                has_agent: !raw["agent"].is_null(),
            })
        })
        .collect()
}

/// Returns the new root pane's IDs from a `workspace create` or
/// `tab create` result.
pub(super) fn parse_place_ids(result: &Value) -> Result<PlaceIds, HerdrError> {
    Ok(PlaceIds {
        root_pane_id: read_text(&result["root_pane"], "pane_id")?,
        workspace_id: read_text(&result["root_pane"], "workspace_id")?,
    })
}

/// Turns the desk's `pane list` result into its board pane.
pub(super) fn parse_desk_board(result: &Value) -> Result<DeskBoard, HerdrError> {
    // Herdr lists panes in tab order, so the first is the board's.
    let board = result["panes"]
        .get(0)
        .ok_or_else(|| HerdrError::Failed("Herdr lists no pane in the desk".to_owned()))?;
    Ok(DeskBoard {
        pane_id: read_text(board, "pane_id")?,
        shown: !board["agent"].is_null() && board["tokens"][GO_TO_TOKEN].is_string(),
    })
}

/// Turns `tab list`'s result into tab IDs in tab order.
pub(super) fn parse_tab_list(result: &Value) -> Result<Vec<String>, HerdrError> {
    let raw_tabs = result["tabs"]
        .as_array()
        .ok_or_else(|| HerdrError::Failed("Herdr's tab list has no tabs".to_owned()))?;
    raw_tabs
        .iter()
        .map(|raw| read_text(raw, "tab_id"))
        .collect()
}

/// Turns `pane process-info`'s result into the pane's shell process
/// and the process group in front.
pub(super) fn parse_process_info(result: &Value) -> Result<ProcessInfo, HerdrError> {
    let info = &result["process_info"];
    // Herdr gives null for a pane whose shell it cannot see.
    let read_number = |field: &str| {
        info[field]
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .ok_or_else(|| make_missing_field_error(field))
    };
    Ok(ProcessInfo {
        shell_pid: read_number("shell_pid")?,
        foreground_group: read_number("foreground_process_group_id")?,
    })
}

/// Turns `workspace list`'s result into workspaces in sidebar order.
pub(super) fn parse_workspace_list(result: &Value) -> Result<Vec<Workspace>, HerdrError> {
    let raw_workspaces = result["workspaces"]
        .as_array()
        .ok_or_else(|| HerdrError::Failed("Herdr's workspace list has no workspaces".to_owned()))?;
    raw_workspaces
        .iter()
        .map(|raw| {
            Ok(Workspace {
                workspace_id: read_text(raw, "workspace_id")?,
                label: read_text(raw, "label")?,
            })
        })
        .collect()
}

/// Returns the label of each enabled machine. `machine list --json`
/// prints a bare list with no `result`, so this takes what it printed.
pub(super) fn parse_machine_list(printed: &[u8]) -> Result<Vec<String>, HerdrError> {
    let machines: Value = serde_json::from_slice(printed)
        .map_err(|error| HerdrError::Failed(format!("Herdr's answer is not JSON: {error}")))?;
    let raw_machines = machines
        .as_array()
        .ok_or_else(|| HerdrError::Failed("Herdr's machine list is not a list".to_owned()))?;
    raw_machines
        .iter()
        .filter(|raw| raw["enabled"].as_bool() == Some(true))
        .map(|raw| read_text(raw, "label"))
        .collect()
}

/// Returns one text field of Herdr's JSON.
fn read_text(raw: &Value, field: &str) -> Result<String, HerdrError> {
    raw[field]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| make_missing_field_error(field))
}

/// Returns the failure for an answer that lacks a field, as after a
/// Herdr upgrade renames one.
pub(super) fn make_missing_field_error(field: &str) -> HerdrError {
    HerdrError::Failed(format!("Herdr's answer has no {field}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// An `agent list` answer copied from Herdr 0.9.1's schema, with
    /// one named agent and one pane where Herdr found an agent nobody
    /// named.
    const AGENT_LIST: &str = include_str!("../../../tests/samples/agent-list.json");

    /// Every command reads agents through this parser. A field Herdr
    /// renamed, or one read from the wrong key, breaks every command
    /// at once. `run_handoff` names the old hub's session and tab from
    /// it, so a misread one sends the session review to the wrong place.
    /// `run_status` reads the mark, folders and machine to decide what
    /// may close. The sidebar pass writes a `go_to` token only where it
    /// differs from the one read here, so a misread one leaves a row
    /// out of the "go to" list or in the wrong place.
    #[test]
    fn parse_agent_reads_herdr_fields() {
        let answer: Value = serde_json::from_str(AGENT_LIST).unwrap();

        let agent = parse_agent(&answer["result"]["agents"][0], Some("laptop")).unwrap();

        assert_eq!(agent.name, "demo-kb-007-impl");
        assert_eq!(agent.status, AgentStatus::Idle);
        assert_eq!(agent.kind, AgentKind::OpenCode);
        assert_eq!(agent.session_id.as_deref(), Some("ses_0a1b2c3d4e5f"));
        assert_eq!(agent.pane_id, "w1:p7");
        assert_eq!(agent.tab_id, "w1:t3");
        assert_eq!(agent.workspace_id, "w1");
        assert!(!agent.focused);
        assert!(agent.marked);
        assert_eq!(agent.state_seq, 12);
        assert_eq!(agent.folders, [PathBuf::from("/home/u/wt/demo-kb-007")]);
        assert_eq!(agent.machine.as_deref(), Some("laptop"));
        assert_eq!(agent.go_to.as_deref(), Some("3-hub"));
    }

    /// Herdr keeps a label for each state, and a pane shows only the
    /// label for its present state. Reading a label set for another
    /// state would show a working agent as `flagged`, so the hub would
    /// send the user to a session that needs nothing.
    #[test]
    fn parse_agent_marks_only_its_present_state() {
        let answer: Value = serde_json::from_str(AGENT_LIST).unwrap();
        // The sample labels only `idle` as needs you.
        let mut raw = answer["result"]["agents"][0].clone();
        raw["agent_status"] = Value::from("working");

        let agent = parse_agent(&raw, None).unwrap();

        assert!(!agent.marked);
    }

    /// A flag set by hand marks idle and done and stays there while the
    /// pane works or is blocked, so missing it the hub would save no
    /// wait for the flag. A mark on blocked alone is the watcher's and
    /// must not count.
    #[test]
    fn parse_agent_reads_idle_or_done_mark() {
        let answer: Value = serde_json::from_str(AGENT_LIST).unwrap();
        // The sample labels only `idle` as needs you.
        let mut working = answer["result"]["agents"][0].clone();
        working["agent_status"] = Value::from("working");
        let mut blocked_only = working.clone();
        blocked_only["state_labels"]["idle"] = Value::Null;
        blocked_only["state_labels"]["blocked"] = Value::from("needs you");

        let working = parse_agent(&working, None).unwrap();
        let blocked_only = parse_agent(&blocked_only, None).unwrap();

        assert!(working.marked_on_idle_or_done);
        assert!(!blocked_only.marked_on_idle_or_done);
    }

    /// A flagged front hub reads `needs you, away` while the user is
    /// away. Missing that mark, `hub status` would stop counting the
    /// hub as waiting on the user.
    #[test]
    fn parse_agent_reads_mark_with_away() {
        let answer: Value = serde_json::from_str(AGENT_LIST).unwrap();
        let mut raw = answer["result"]["agents"][0].clone();
        raw["state_labels"]["idle"] = Value::from("needs you, away");

        let agent = parse_agent(&raw, None).unwrap();

        assert!(agent.marked);
    }

    /// `agent get` leaves out `name` for a hub pane after the hub's
    /// OpenCode restarts there. Failing on it hides the hub's context,
    /// so `run_next` never tells the hub to hand off.
    #[test]
    fn parse_agent_reads_missing_name_as_empty() {
        let answer: Value = serde_json::from_str(AGENT_LIST).unwrap();
        let mut raw = answer["result"]["agents"][0].clone();
        raw.as_object_mut().unwrap().remove("name");

        let agent = parse_agent(&raw, None).unwrap();

        assert_eq!(agent.name, "");
        assert_eq!(agent.pane_id, "w1:p7");
    }

    /// Herdr lists a pane with no name when nobody started its agent by
    /// name. Reading that pane as a session would break `run_go` and
    /// `run_gather` whenever such a pane is open. The sidebar pass must
    /// still see it, since a front hub can run with no name.
    #[test]
    fn parse_agent_list_keeps_unnamed_when_asked() {
        let answer: Value = serde_json::from_str(AGENT_LIST).unwrap();

        let named = parse_agent_list(&answer["result"], None, false).unwrap();
        let every_pane = parse_agent_list(&answer["result"], None, true).unwrap();

        let read_panes = |agents: &[Agent]| -> Vec<String> {
            agents.iter().map(|agent| agent.pane_id.clone()).collect()
        };
        assert_eq!(read_panes(&named), ["w1:p7"]);
        assert_eq!(read_panes(&every_pane), ["w1:p7", "w2:p1"]);
        assert_eq!(every_pane[1].name, "");
    }

    /// Herdr lists a new agent by name before it detects which program
    /// runs there, with a null or missing `agent` field. That entry must
    /// stay in the list with an unknown state, whatever state Herdr
    /// gives, so a message for it waits.
    /// Left out, the session looks gone, and its message is marked not
    /// sent or moved to an older session of the card.
    #[test]
    fn parse_agent_list_keeps_undetected_agents_unknown() {
        let result = json!({"agents": [
            {
                "name": "docs-fix",
                "agent": null,
                "agent_status": "idle",
                "pane_id": "w4:p2",
                "workspace_id": "w4",
                "tab_id": "w4:t2",
                "focused": false,
                "state_change_seq": 1,
            },
            {
                "name": "notes-fix",
                "agent": "opencode",
                "agent_status": "idle",
                "pane_id": "w4:p3",
                "workspace_id": "w4",
                "tab_id": "w4:t3",
                "focused": false,
                "state_change_seq": 1288,
            },
            {
                "name": "plan-fix",
                "agent_status": "idle",
                "pane_id": "w4:p4",
                "workspace_id": "w4",
                "tab_id": "w4:t4",
                "focused": false,
                "state_change_seq": 2,
            },
        ]});

        let agents = parse_agent_list(&result, None, false).unwrap();

        let states: Vec<(&str, AgentStatus)> = agents
            .iter()
            .map(|agent| (agent.name.as_str(), agent.status))
            .collect();
        assert_eq!(
            states,
            [
                ("docs-fix", AgentStatus::Unknown),
                ("notes-fix", AgentStatus::Idle),
                ("plan-fix", AgentStatus::Unknown),
            ]
        );
    }

    /// The tidy pass closes a shell pane only with its finished agent's
    /// tab. An agent pane read as a shell could let its tab close under
    /// a session that is not finished.
    #[test]
    fn parse_pane_list_tells_shells_from_agents() {
        let result = json!({"panes": [
            {"pane_id": "w1:p7", "tab_id": "w1:t3", "focused": false, "agent": "opencode"},
            {"pane_id": "w1:p8", "tab_id": "w1:t3", "focused": true, "agent": null},
        ]});

        let panes = parse_pane_list(&result).unwrap();

        let read: Vec<(&str, &str, bool, bool)> = panes
            .iter()
            .map(|pane| {
                (
                    pane.pane_id.as_str(),
                    pane.tab_id.as_str(),
                    pane.focused,
                    pane.has_agent,
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("w1:p7", "w1:t3", false, true),
                ("w1:p8", "w1:t3", true, false)
            ]
        );
    }
}
