//! Calls Herdr, the terminal program that runs the sessions, through
//! the `herdr` command and its socket. Read the `Herdr` trait first.
//! Tests use an in-memory double in its place.

use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

const LABEL_SOURCE: &str = "pde-hub";
/// What the desk's board pane reports as its agent program.
const DESK_AGENT: &str = "desk";
const NEEDS_YOU: &str = "needs you";
/// The label of a marked idle or done state on the row that shows the
/// word "away".
const NEEDS_YOU_AWAY: &str = "needs you, away";
/// The pane token that keeps the front hubs and the desk at the top of
/// the filtered agent list. Herdr sorts its values as text, and
/// `commands::sidebar` picks values that sort in the user's order.
const GO_TO_TOKEN: &str = "go_to";
/// The pane token that keeps a flagged session in the agent filter.
const NEEDS_YOU_TOKEN: &str = "needs_you";
const PROMPT_TIME_LIMIT_MS: &str = "30000";
/// Long enough for OpenCode to load the folder and open the session.
const START_TIME_LIMIT_MS: &str = "90000";
/// Keeps a stuck Herdr from holding `run_gather` forever.
const SOCKET_TIME_LIMIT: Duration = Duration::from_secs(10);

/// Calls Herdr. `HerdrCli` runs the real command; tests use
/// `InMemoryHerdr` from `tests/common`.
pub trait Herdr {
    /// Returns every named agent, the hub's own included.
    fn list_agents(&self) -> Result<Vec<Agent>, HerdrError>;
    /// Returns every agent pane, each agent nobody named included with
    /// an empty name.
    fn list_agent_panes(&self) -> Result<Vec<Agent>, HerdrError>;
    /// Returns one agent by name or pane ID.
    fn get_agent(&self, target: &str) -> Result<Agent, HerdrError>;
    /// Submits text and waits up to 30 seconds until the agent works
    /// or blocks.
    fn prompt(&self, name: &str, text: &str) -> Result<(), HerdrError>;
    /// Returns the visible part of the agent's terminal.
    fn read_screen(&self, name: &str) -> Result<String, HerdrError>;
    /// Sends one Enter key press to the agent.
    fn press_enter(&self, name: &str) -> Result<(), HerdrError>;
    /// Waits up to 30 seconds for the agent to start working or block.
    fn wait_until_started(&self, name: &str) -> Result<(), HerdrError>;
    /// Shows "needs you" in place of each given state. A mark on idle
    /// also keeps the session in the filtered agent list. Pass `away`
    /// only for the first front hub's row while the user is away. The
    /// call then sends that row's whole label set, such as
    /// `working=hub busy, away` and `idle=needs you, away`, since each
    /// call replaces every label that `hub` set on the row before.
    fn mark_needs_you(
        &self,
        pane_id: &str,
        states: &[AgentStatus],
        away: bool,
    ) -> Result<(), HerdrError>;
    /// Removes the hub's state labels and "needs you" token from a pane.
    /// Pass `away` only for the first front hub's row while the user is
    /// away. Herdr refuses a call that both clears and sets labels, so
    /// the call then clears the token and sets the "hub busy" and
    /// "hub free" labels with the word "away", as `show_waiting_count`
    /// does with a count of 0.
    fn clear_marks(&self, pane_id: &str, away: bool) -> Result<(), HerdrError>;
    /// Sets a hub's `go_to` token, which keeps it in the filtered agent
    /// list in that place, and labels its row "hub busy" or "hub free",
    /// with the word "away" after it when `away` is set.
    fn tag_hub_pane(&self, pane_id: &str, go_to: &str, away: bool) -> Result<(), HerdrError>;
    /// Labels a hub's row as `tag_hub_pane` does, and adds the count of
    /// questions that wait on the user, such as
    /// "hub free, away, 2 for you". A count of 0 adds no count.
    fn show_waiting_count(&self, pane_id: &str, count: usize, away: bool)
    -> Result<(), HerdrError>;
    /// Sets a pane's `go_to` token, or clears it with `None`.
    fn set_go_to(&self, pane_id: &str, go_to: Option<&str>) -> Result<(), HerdrError>;
    /// Returns the desk's first pane, where the board runs.
    fn find_desk_board(&self, workspace_id: &str) -> Result<DeskBoard, HerdrError>;
    /// Reports the desk's board pane as an agent named `desk` with the
    /// `go_to` token, so the filtered agent list shows it.
    fn show_desk_as_agent(&self, board_pane_id: &str, go_to: &str) -> Result<(), HerdrError>;
    /// Makes Herdr's agent list, headed "go to", show only the panes
    /// with a `go_to` token, in its order, and the sessions that wait
    /// on the user, through Herdr's socket.
    fn filter_agent_list(&self) -> Result<(), HerdrError>;
    /// Returns every pane with its tab and focus, plain shells included.
    fn list_panes(&self) -> Result<Vec<Pane>, HerdrError>;
    /// Returns a workspace's tab IDs in tab order.
    fn list_tabs(&self, workspace_id: &str) -> Result<Vec<String>, HerdrError>;
    /// Returns a pane's shell process and the process group in front.
    fn read_process_info(&self, pane_id: &str) -> Result<ProcessInfo, HerdrError>;
    /// Returns workspaces in sidebar order, top first.
    fn list_workspaces(&self) -> Result<Vec<Workspace>, HerdrError>;
    /// Makes an unfocused workspace and returns its root pane.
    fn create_workspace(&self, place: &NewPlace) -> Result<PlaceIds, HerdrError>;
    /// Makes an unfocused tab in a workspace and returns its root pane.
    fn create_tab(&self, workspace_id: &str, place: &NewPlace) -> Result<PlaceIds, HerdrError>;
    /// Runs a command line at a pane's shell prompt, as if typed.
    fn run_in_pane(&self, pane_id: &str, command: &str) -> Result<(), HerdrError>;
    /// Starts an agent at a pane's shell prompt.
    fn start_agent(&self, start: &AgentStart) -> Result<(), HerdrError>;
    /// Closes one tab and every pane in it.
    fn close_tab(&self, tab_id: &str) -> Result<(), HerdrError>;
    /// Shows the agent's pane in every terminal attached to Herdr.
    fn focus_agent(&self, name: &str) -> Result<(), HerdrError>;
    /// Moves workspaces into one block before another, through
    /// Herdr's socket.
    fn move_workspaces(&self, ids: &[String], before_id: &str) -> Result<(), HerdrError>;
    /// Moves a pane, with its running agent, into a new tab. Herdr gives
    /// the moved pane a new pane ID.
    fn move_pane(&self, pane_id: &str, destination: &PaneDestination) -> Result<(), HerdrError>;
    /// Moves a tab before the tab at `index`, 0 first, or to the end
    /// when `index` is the tab count.
    fn move_tab(&self, tab_id: &str, index: usize) -> Result<(), HerdrError>;
    /// Returns a Herdr for a saved machine, for a held message sent
    /// with `--machine`.
    fn clone_for_machine(&self, label: &str) -> Box<dyn Herdr + '_>;
    /// Returns the label of each enabled saved machine, such as the
    /// `laptop` in `herdr --machine laptop`.
    fn list_machines(&self) -> Result<Vec<String>, HerdrError>;
}

/// Runs the `herdr` command, on this machine or a saved one.
pub struct HerdrCli {
    program: PathBuf,
    machine: Option<String>,
    socket: PathBuf,
}

impl HerdrCli {
    /// Runs `program`, which `main` gives as `herdr` and adapter tests
    /// give as a script path, so no test changes `PATH`.
    pub fn new(program: PathBuf, machine: Option<String>, socket: PathBuf) -> HerdrCli {
        HerdrCli {
            program,
            machine,
            socket,
        }
    }

    /// Runs `herdr` with `args` and returns what it printed.
    fn run_herdr(&self, args: &[&str]) -> Result<Vec<u8>, HerdrError> {
        let mut command = Command::new(&self.program);
        if let Some(machine) = &self.machine {
            command.arg("--machine").arg(machine);
        }
        let output = command.args(args).output().map_err(|error| {
            HerdrError::Failed(format!("cannot run {}: {error}", self.program.display()))
        })?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        // Herdr prints its JSON error on stderr, so both outputs are read.
        let refusal = [&output.stdout, &output.stderr]
            .into_iter()
            .find_map(|printed| {
                let answer: Value = serde_json::from_slice(printed).ok()?;
                read_refusal(&answer)
            });
        if let Some(refusal) = refusal {
            return Err(refusal);
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if stderr.is_empty() {
            Err(HerdrError::Failed(format!(
                "herdr ended with {}",
                output.status
            )))
        } else {
            Err(HerdrError::Failed(stderr))
        }
    }

    /// Sends pane label options to Herdr for one pane.
    fn report_pane_labels(&self, pane_id: &str, options: &[&str]) -> Result<(), HerdrError> {
        // Herdr takes the pane ID before --source and refuses it after.
        let mut args = vec!["pane", "report-metadata", pane_id, "--source", LABEL_SOURCE];
        args.extend_from_slice(options);
        self.run_herdr(&args).map(drop)
    }

    /// Runs `command`, such as `tab create --no-focus`, with the place's
    /// label, folder and environment, and returns the new root pane.
    fn create_place(&self, command: &[&str], place: &NewPlace) -> Result<PlaceIds, HerdrError> {
        let cwd = place.cwd.to_string_lossy();
        let env: Vec<String> = place
            .env
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        let mut args = command.to_vec();
        args.extend(["--label", place.label.as_str(), "--cwd", cwd.as_ref()]);
        for pair in &env {
            args.push("--env");
            args.push(pair);
        }
        let printed = self.run_herdr(&args)?;
        let result = read_result(&printed)?;
        Ok(PlaceIds {
            root_pane_id: read_text(&result["root_pane"], "pane_id")?,
            workspace_id: read_text(&result["root_pane"], "workspace_id")?,
        })
    }
}

impl Herdr for HerdrCli {
    fn list_agents(&self) -> Result<Vec<Agent>, HerdrError> {
        let printed = self.run_herdr(&["agent", "list"])?;
        parse_agent_list(&read_result(&printed)?, self.machine.as_deref(), false)
    }

    fn list_agent_panes(&self) -> Result<Vec<Agent>, HerdrError> {
        let printed = self.run_herdr(&["agent", "list"])?;
        parse_agent_list(&read_result(&printed)?, self.machine.as_deref(), true)
    }

    fn get_agent(&self, target: &str) -> Result<Agent, HerdrError> {
        let printed = self.run_herdr(&["agent", "get", target])?;
        let agent = parse_agent(&read_result(&printed)?["agent"], self.machine.as_deref())?;
        if agent.name.is_empty() {
            return Err(make_missing_field_error("name"));
        }
        Ok(agent)
    }

    fn prompt(&self, name: &str, text: &str) -> Result<(), HerdrError> {
        let args = [
            "agent",
            "prompt",
            name,
            text,
            "--wait",
            "--until",
            "working",
            "--until",
            "blocked",
            "--timeout",
            PROMPT_TIME_LIMIT_MS,
        ];
        self.run_herdr(&args).map(drop)
    }

    fn read_screen(&self, name: &str) -> Result<String, HerdrError> {
        let printed = self.run_herdr(&["agent", "read", name, "--source", "visible"])?;
        Ok(String::from_utf8_lossy(&printed).into_owned())
    }

    fn press_enter(&self, name: &str) -> Result<(), HerdrError> {
        self.run_herdr(&["agent", "send-keys", name, "Enter"])
            .map(drop)
    }

    fn wait_until_started(&self, name: &str) -> Result<(), HerdrError> {
        let args = [
            "agent",
            "wait",
            name,
            "--until",
            "working",
            "--until",
            "blocked",
            "--timeout",
            PROMPT_TIME_LIMIT_MS,
        ];
        self.run_herdr(&args).map(drop)
    }

    fn mark_needs_you(
        &self,
        pane_id: &str,
        states: &[AgentStatus],
        away: bool,
    ) -> Result<(), HerdrError> {
        let labels = format_mark_labels(states, away);
        let mut options = Vec::new();
        for label in &labels {
            options.push("--state-label");
            options.push(label.as_str());
        }
        // The filter cannot read labels, and it keeps a blocked session
        // by its state, so only a mark on idle needs the token.
        let token = format!("{NEEDS_YOU_TOKEN}=yes");
        if states.contains(&AgentStatus::Idle) {
            options.extend(["--token", token.as_str()]);
        }
        self.report_pane_labels(pane_id, &options)
    }

    fn clear_marks(&self, pane_id: &str, away: bool) -> Result<(), HerdrError> {
        if !away {
            let options = ["--clear-state-labels", "--clear-token", NEEDS_YOU_TOKEN];
            return self.report_pane_labels(pane_id, &options);
        }
        // Setting the labels replaces the marks, and Herdr refuses a
        // call that also sends --clear-state-labels.
        let labels = format_hub_labels(0, true);
        let mut options = vec!["--clear-token", NEEDS_YOU_TOKEN];
        for label in &labels {
            options.extend(["--state-label", label.as_str()]);
        }
        self.report_pane_labels(pane_id, &options)
    }

    fn tag_hub_pane(&self, pane_id: &str, go_to: &str, away: bool) -> Result<(), HerdrError> {
        let token = format!("{GO_TO_TOKEN}={go_to}");
        let labels = format_hub_labels(0, away);
        let mut options = vec!["--token", token.as_str()];
        for label in &labels {
            options.extend(["--state-label", label.as_str()]);
        }
        self.report_pane_labels(pane_id, &options)
    }

    fn show_waiting_count(
        &self,
        pane_id: &str,
        count: usize,
        away: bool,
    ) -> Result<(), HerdrError> {
        let labels = format_hub_labels(count, away);
        let mut options = Vec::new();
        for label in &labels {
            options.extend(["--state-label", label.as_str()]);
        }
        self.report_pane_labels(pane_id, &options)
    }

    fn set_go_to(&self, pane_id: &str, go_to: Option<&str>) -> Result<(), HerdrError> {
        match go_to {
            Some(go_to) => {
                let token = format!("{GO_TO_TOKEN}={go_to}");
                self.report_pane_labels(pane_id, &["--token", token.as_str()])
            }
            None => self.report_pane_labels(pane_id, &["--clear-token", GO_TO_TOKEN]),
        }
    }

    fn find_desk_board(&self, workspace_id: &str) -> Result<DeskBoard, HerdrError> {
        let printed = self.run_herdr(&["pane", "list", "--workspace", workspace_id])?;
        let result = read_result(&printed)?;
        // Herdr lists panes in tab order, so the first is the board's.
        let board = result["panes"]
            .get(0)
            .ok_or_else(|| HerdrError::Failed("Herdr lists no pane in the desk".to_owned()))?;
        Ok(DeskBoard {
            pane_id: read_text(board, "pane_id")?,
            shown: !board["agent"].is_null() && board["tokens"][GO_TO_TOKEN].is_string(),
        })
    }

    fn show_desk_as_agent(&self, board_pane_id: &str, go_to: &str) -> Result<(), HerdrError> {
        let report = [
            "pane",
            "report-agent",
            board_pane_id,
            "--source",
            LABEL_SOURCE,
            "--agent",
            DESK_AGENT,
            "--state",
            "idle",
        ];
        self.run_herdr(&report)?;
        let token = format!("{GO_TO_TOKEN}={go_to}");
        let options = [
            "--token",
            token.as_str(),
            "--state-label",
            "idle=your desk",
            "--state-label",
            "done=your desk",
        ];
        self.report_pane_labels(board_pane_id, &options)
    }

    fn filter_agent_list(&self) -> Result<(), HerdrError> {
        // Herdr's `done` is an idle agent the user has not looked at yet.
        // A flagged session shows while idle or done, as its mark does.
        // Panes without the token sort after those with it.
        let params = json!({
            "source": LABEL_SOURCE,
            "label": "go to",
            "filter": {"op": "any", "filters": [
                {"op": "exists", "field": {"token": GO_TO_TOKEN}},
                {"op": "eq", "field": "status", "value": "blocked"},
                {"op": "all", "filters": [
                    {"op": "eq", "field": {"token": NEEDS_YOU_TOKEN}, "value": "yes"},
                    {"op": "in", "field": "status", "values": ["idle", "done"]},
                ]},
            ]},
            "sort": [
                {"field": {"token": GO_TO_TOKEN}, "order": "asc"},
                {"field": "attention", "order": "desc"},
                {"field": "state_change_seq", "order": "desc"},
            ],
        });
        call_socket(&self.socket, "agent.view.set", params)
    }

    fn list_panes(&self) -> Result<Vec<Pane>, HerdrError> {
        let printed = self.run_herdr(&["pane", "list"])?;
        parse_pane_list(&read_result(&printed)?)
    }

    fn list_tabs(&self, workspace_id: &str) -> Result<Vec<String>, HerdrError> {
        let printed = self.run_herdr(&["tab", "list", "--workspace", workspace_id])?;
        let result = read_result(&printed)?;
        let raw_tabs = result["tabs"]
            .as_array()
            .ok_or_else(|| HerdrError::Failed("Herdr's tab list has no tabs".to_owned()))?;
        raw_tabs
            .iter()
            .map(|raw| read_text(raw, "tab_id"))
            .collect()
    }

    fn read_process_info(&self, pane_id: &str) -> Result<ProcessInfo, HerdrError> {
        let printed = self.run_herdr(&["pane", "process-info", "--pane", pane_id])?;
        let result = read_result(&printed)?;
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

    fn list_workspaces(&self) -> Result<Vec<Workspace>, HerdrError> {
        let printed = self.run_herdr(&["workspace", "list"])?;
        let result = read_result(&printed)?;
        let raw_workspaces = result["workspaces"].as_array().ok_or_else(|| {
            HerdrError::Failed("Herdr's workspace list has no workspaces".to_owned())
        })?;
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

    fn create_workspace(&self, place: &NewPlace) -> Result<PlaceIds, HerdrError> {
        self.create_place(&["workspace", "create", "--no-focus"], place)
    }

    fn create_tab(&self, workspace_id: &str, place: &NewPlace) -> Result<PlaceIds, HerdrError> {
        let command = ["tab", "create", "--no-focus", "--workspace", workspace_id];
        self.create_place(&command, place)
    }

    fn run_in_pane(&self, pane_id: &str, command: &str) -> Result<(), HerdrError> {
        self.run_herdr(&["pane", "run", pane_id, command]).map(drop)
    }

    fn start_agent(&self, start: &AgentStart) -> Result<(), HerdrError> {
        let mut args = vec![
            "agent",
            "start",
            start.name.as_str(),
            "--kind",
            start.kind,
            "--pane",
            start.pane_id.as_str(),
            "--timeout",
            START_TIME_LIMIT_MS,
            "--",
        ];
        args.extend(start.args.iter().map(String::as_str));
        self.run_herdr(&args).map(drop)
    }

    fn close_tab(&self, tab_id: &str) -> Result<(), HerdrError> {
        self.run_herdr(&["tab", "close", tab_id]).map(drop)
    }

    fn focus_agent(&self, name: &str) -> Result<(), HerdrError> {
        self.run_herdr(&["agent", "focus", name]).map(drop)
    }

    fn move_workspaces(&self, ids: &[String], before_id: &str) -> Result<(), HerdrError> {
        // The herdr command cannot reorder workspaces, so this one call
        // goes through the socket.
        let params = json!({"workspace_ids": ids, "before_workspace_id": before_id});
        call_socket(&self.socket, "workspace.move_block", params)
    }

    fn move_pane(&self, pane_id: &str, destination: &PaneDestination) -> Result<(), HerdrError> {
        let destination = match destination {
            PaneDestination::NewTab {
                workspace_id,
                label,
            } => json!({"type": "new_tab", "workspace_id": workspace_id, "label": label}),
            PaneDestination::NewWorkspace { label } => {
                json!({"type": "new_workspace", "label": label, "tab_label": label})
            }
        };
        let params = json!({"pane_id": pane_id, "destination": destination, "focus": false});
        call_socket(&self.socket, "pane.move", params)
    }

    fn move_tab(&self, tab_id: &str, index: usize) -> Result<(), HerdrError> {
        let params = json!({"tab_id": tab_id, "insert_index": index});
        call_socket(&self.socket, "tab.move", params)
    }

    fn clone_for_machine(&self, label: &str) -> Box<dyn Herdr + '_> {
        Box::new(HerdrCli {
            program: self.program.clone(),
            machine: Some(label.to_owned()),
            socket: self.socket.clone(),
        })
    }

    fn list_machines(&self) -> Result<Vec<String>, HerdrError> {
        // Herdr keeps saved machines in the client's own state and does
        // not forward `machine` commands, so another machine has none.
        if self.machine.is_some() {
            return Ok(Vec::new());
        }
        let printed = self.run_herdr(&["machine", "list", "--json"])?;
        let machines: Value = serde_json::from_slice(&printed)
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
}

/// One agent as Herdr lists it.
#[derive(Clone, Debug)]
pub struct Agent {
    /// Empty when Herdr gives no name, either for an agent nobody
    /// named, which only `Herdr::list_agent_panes` returns, or for a
    /// pane that lost its name, as after the hub's OpenCode restarts.
    pub name: String,
    pub status: AgentStatus,
    pub kind: AgentKind,
    /// The OpenCode or Claude Code session ID, once Herdr has seen it.
    pub session_id: Option<String>,
    pub pane_id: String,
    pub tab_id: String,
    pub workspace_id: String,
    pub focused: bool,
    /// The pane shows "needs you" for its present state.
    pub marked: bool,
    /// Herdr's count of state changes, which tells one blocked state
    /// from the next.
    pub state_seq: u64,
    /// Its working folder and its foreground process's folder, as
    /// Herdr gives them.
    pub folders: Vec<PathBuf>,
    /// The saved machine it runs on, or `None` for this one.
    pub machine: Option<String>,
    /// The pane's `go_to` token, which sets its place in the filtered
    /// agent list. Herdr drops the token when its server restarts.
    pub go_to: Option<String>,
}

/// Herdr's state for an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentStatus {
    Working,
    Idle,
    Done,
    Blocked,
    /// Herdr's own `unknown`, or a state this hub does not know yet.
    Unknown,
}

impl AgentStatus {
    /// Returns Herdr's word for the state, as its labels take it.
    fn as_str(self) -> &'static str {
        match self {
            AgentStatus::Working => "working",
            AgentStatus::Idle => "idle",
            AgentStatus::Done => "done",
            AgentStatus::Blocked => "blocked",
            AgentStatus::Unknown => "unknown",
        }
    }
}

/// Which agent program runs in the pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentKind {
    OpenCode,
    Pi,
    Claude,
    /// Any other, such as `codex`, by Herdr's name for it. Empty while
    /// Herdr has not yet detected the program.
    Other(String),
}

impl AgentKind {
    /// Returns Herdr's name for the program, such as `opencode`. The
    /// name is empty while Herdr has not detected the program.
    pub fn as_herdr_name(&self) -> &str {
        match self {
            AgentKind::OpenCode => "opencode",
            AgentKind::Pi => "pi",
            AgentKind::Claude => "claude",
            AgentKind::Other(name) => name,
        }
    }
}

/// One pane as `pane list` shows it. Herdr's pane list holds no agent
/// names, so a session's pane is found by its pane ID.
#[derive(Clone, Debug)]
pub struct Pane {
    pub pane_id: String,
    pub tab_id: String,
    pub focused: bool,
    /// False for a plain shell pane.
    pub has_agent: bool,
}

/// The desk's first pane, where the board runs.
#[derive(Clone, Debug)]
pub struct DeskBoard {
    pub pane_id: String,
    /// The pane has an agent and the `go_to` token, so the filtered
    /// list shows it in the desk's place. The agent is the `desk`
    /// report, or a session the user runs there, whose own report
    /// replaces it. Herdr drops both when its server restarts.
    pub shown: bool,
}

/// A pane's shell and the process group in front, from
/// `pane process-info`.
#[derive(Clone, Copy, Debug)]
pub struct ProcessInfo {
    pub shell_pid: u32,
    pub foreground_group: u32,
}

/// One workspace in sidebar order.
#[derive(Clone, Debug)]
pub struct Workspace {
    pub workspace_id: String,
    /// Its name in the sidebar, such as `DEMO-KB-007 impl`.
    pub label: String,
}

/// A new workspace or tab to make.
#[derive(Clone, Debug)]
pub struct NewPlace {
    pub label: String,
    pub cwd: PathBuf,
    /// Set in the pane's environment, such as `HUB_RUN`.
    pub env: Vec<(String, String)>,
}

/// Where `Herdr::move_pane` puts a pane. Each makes a new tab named
/// `label`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneDestination {
    /// A new last tab in an open workspace.
    NewTab { workspace_id: String, label: String },
    /// A new workspace, named `label` like its one tab.
    NewWorkspace { label: String },
}

/// The IDs Herdr gives a new workspace or tab.
#[derive(Clone, Debug)]
pub struct PlaceIds {
    pub root_pane_id: String,
    pub workspace_id: String,
}

/// An agent to start in a pane.
#[derive(Clone, Debug)]
pub struct AgentStart {
    pub name: String,
    pub pane_id: String,
    /// Herdr's `--kind` for the agent's program, such as `opencode`.
    pub kind: &'static str,
    /// The agent's own arguments, after `--`.
    pub args: Vec<String>,
}

/// A Herdr call that failed. Each variant holds the words `main` prints
/// after `hub: `.
#[derive(Debug)]
pub enum HerdrError {
    /// Herdr answered with an error code and message.
    Refused { code: HerdrCode, message: String },
    /// `herdr` could not run or exited without a JSON error, or the
    /// socket gave no usable answer.
    Failed(String),
}

/// The Herdr error codes the hub acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HerdrCode {
    AgentPromptStalled,
    Timeout,
    AgentNotFound,
    /// Any other code, such as `agent_blocked`, or none.
    Other(String),
}

impl HerdrError {
    /// Tells whether Herdr may have taken the text before it failed.
    /// Herdr reports a stall or a timeout only after the text went in.
    pub(crate) fn may_have_arrived(&self) -> bool {
        matches!(
            self,
            HerdrError::Refused {
                code: HerdrCode::AgentPromptStalled | HerdrCode::Timeout,
                ..
            }
        )
    }

    /// Tells whether no live agent has the name.
    pub(crate) fn is_agent_not_found(&self) -> bool {
        matches!(
            self,
            HerdrError::Refused {
                code: HerdrCode::AgentNotFound,
                ..
            }
        )
    }
}

/// Writes the message `main` prints after `hub: `.
impl fmt::Display for HerdrError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HerdrError::Refused { message, .. } | HerdrError::Failed(message) => {
                formatter.write_str(message)
            }
        }
    }
}

/// Lets `HubError::source` return it.
impl std::error::Error for HerdrError {}

/// Returns a hub row's `--state-label` values, such as
/// `idle=hub free, away, 2 for you`, without `, away` when `away` is
/// false and with no count when `waiting` is 0.
fn format_hub_labels(waiting: usize, away: bool) -> [String; 3] {
    let away = if away { ", away" } else { "" };
    let count = if waiting == 0 {
        String::new()
    } else {
        format!(", {waiting} for you")
    };
    [
        format!("working=hub busy{away}{count}"),
        format!("idle=hub free{away}{count}"),
        format!("done=hub free{away}{count}"),
    ]
}

/// Returns the `--state-label` values of a mark on `states`. With
/// `away` they are the row's whole set, so a mark on idle gives
/// `working=hub busy, away`, `idle=needs you, away` and
/// `done=hub free, away`. A marked blocked state reads plain
/// `needs you`.
fn format_mark_labels(states: &[AgentStatus], away: bool) -> Vec<String> {
    if !away {
        return states
            .iter()
            .map(|state| format!("{}={NEEDS_YOU}", state.as_str()))
            .collect();
    }
    let [working, idle, done] = format_hub_labels(0, true);
    let mark = |state: AgentStatus, hub_label: String| {
        if states.contains(&state) {
            format!("{}={NEEDS_YOU_AWAY}", state.as_str())
        } else {
            hub_label
        }
    };
    let mut labels = vec![
        working,
        mark(AgentStatus::Idle, idle),
        mark(AgentStatus::Done, done),
    ];
    if states.contains(&AgentStatus::Blocked) {
        labels.push(format!("blocked={NEEDS_YOU}"));
    }
    labels
}

/// Returns the refusal in an answer's `error` object, or `None` when
/// the answer holds no error message.
fn read_refusal(answer: &Value) -> Option<HerdrError> {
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
fn read_result(printed: &[u8]) -> Result<Value, HerdrError> {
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
fn parse_agent_list(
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
fn parse_agent(raw: &Value, machine: Option<&str>) -> Result<Agent, HerdrError> {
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
        marked: matches!(
            raw["state_labels"][status_word].as_str(),
            Some(NEEDS_YOU | NEEDS_YOU_AWAY)
        ),
        state_seq: raw["state_change_seq"]
            .as_u64()
            .ok_or_else(|| make_missing_field_error("state_change_seq"))?,
        folders,
        machine: machine.map(str::to_owned),
        go_to: raw["tokens"][GO_TO_TOKEN].as_str().map(str::to_owned),
    })
}

/// Turns `pane list`'s result into panes. A pane whose `agent` is null
/// is a plain shell.
fn parse_pane_list(result: &Value) -> Result<Vec<Pane>, HerdrError> {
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

/// Returns one text field of Herdr's JSON.
fn read_text(raw: &Value, field: &str) -> Result<String, HerdrError> {
    raw[field]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| make_missing_field_error(field))
}

/// Returns the failure for an answer that lacks a field, as after a
/// Herdr upgrade renames one.
fn make_missing_field_error(field: &str) -> HerdrError {
    HerdrError::Failed(format!("Herdr's answer has no {field}"))
}

/// Sends one request to Herdr's socket and checks its answer.
fn call_socket(socket: &Path, method: &str, params: Value) -> Result<(), HerdrError> {
    let make_unreachable_error = |error: io::Error| {
        HerdrError::Failed(format!(
            "cannot reach Herdr at {}: {error}",
            socket.display()
        ))
    };
    let mut stream = UnixStream::connect(socket).map_err(make_unreachable_error)?;
    stream
        .set_read_timeout(Some(SOCKET_TIME_LIMIT))
        .map_err(make_unreachable_error)?;
    stream
        .set_write_timeout(Some(SOCKET_TIME_LIMIT))
        .map_err(make_unreachable_error)?;
    let request = json!({"id": "hub", "method": method, "params": params});
    writeln!(stream, "{request}").map_err(make_unreachable_error)?;
    let mut answer = String::new();
    BufReader::new(stream)
        .read_line(&mut answer)
        .map_err(make_unreachable_error)?;
    let no_usable_answer =
        || HerdrError::Failed(format!("Herdr gave no usable answer: {answer:?}"));
    let reply: Value = serde_json::from_str(&answer).map_err(|_| no_usable_answer())?;
    if let Some(refusal) = read_refusal(&reply) {
        return Err(refusal);
    }
    if reply.get("result").is_none() {
        return Err(no_usable_answer());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An `agent list` answer copied from Herdr 0.9.1's schema, with
    /// one named agent and one pane where Herdr found an agent nobody
    /// named.
    const AGENT_LIST: &str = include_str!("../../tests/samples/agent-list.json");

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
