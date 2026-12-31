package cmd

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"pdev/internal/approval"
)

type herdrRequest struct {
	ID     string `json:"id"`
	Method string `json:"method"`
	Params any    `json:"params"`
}

type agentInfo struct {
	Pane      string
	Workspace string
	Title     string
}

// herdrError is Herdr's answer to a refused socket request, such as ui_busy
// while another popup is open.
type herdrError struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}

func (e *herdrError) Error() string {
	return fmt.Sprintf("herdr: %s (%s)", e.Message, e.Code)
}

// notifyRequest marks the agent's pane in the sidebar and opens the approval
// popup and a notification when the agent runs inside Herdr. Errors are not
// returned; when the popup does not open, the notification says why. The
// request can be answered on the phone or in a terminal instead.
func notifyRequest(rec *approval.Record) {
	if os.Getenv("HERDR_ENV") != "1" {
		return
	}
	_ = reportMarker(rec.PaneID, true)
	// An answer can arrive, and clear the marker, before it was set.
	if !isStillPending(rec.ID) {
		clearRecordMarker(rec)
		return
	}
	body := "Approval is waiting"
	if err := openApproval(rec.ID, isOutOfSight); err != nil {
		// Only the inbox moves to the open popup; a new request must not move
		// the screen while the user types elsewhere.
		body, _ = popupFailure(err)
	} else if workspace := focusedWorkspace(); workspace != "" {
		// Herdr draws the popup only in the workspace focused when it opened,
		// which need not be the agent's.
		body = "Answer the popup in " + workspace
	}
	_ = exec.Command(
		herdrPath(),
		"notification",
		"show",
		notificationTitle(rec.Card),
		"--body",
		body,
		"--sound",
		"request",
	).Run()
}

// Tests replace this to put a fake herdr beside the program.
var thisProgram = os.Executable

// Finds herdr on PATH, then beside this program in ~/.local/bin, which the
// PATH of Herdr's server can lack, or else returns "herdr" to fail with "not
// found in $PATH". HERDR_BIN_PATH is not used, since after a reinstall it can
// name the server's deleted binary.
func herdrPath() string {
	if path, err := exec.LookPath("herdr"); err == nil {
		return path
	}
	if self, err := thisProgram(); err == nil {
		if path := filepath.Join(filepath.Dir(self), "herdr"); approval.IsExecutable(path) {
			return path
		}
	}
	return "herdr"
}

// A Herdr client attached to several computers shows each one's
// notifications without saying which computer sent it, and the popup is
// drawn only when that computer is selected. A card with no tool name
// gets the title "Approval on HOST".
func notificationTitle(c approval.Card) string {
	title := "Approval"
	if c.Tool != "" {
		title = c.Tool + " approval"
	}
	host, err := os.Hostname()
	if err != nil || host == "" {
		return title
	}
	return title + " on " + host
}

// Turns a popup that did not open into a notification body.
func popupFailure(err error) (body, workspace string) {
	if !isUIBusy(err) {
		return "Cannot open the approval popup: " + err.Error(), ""
	}
	// A PID of 0 or less would make ProcessAlive signal a process group.
	if popup, err := approval.LoadPopup(); err == nil && popup.Workspace != "" && popup.PID > 0 && approval.ProcessAlive(popup.PID) {
		where := workspaceLabel(popup.Workspace)
		if popup.Name != "" {
			return popup.Name + " is open in " + where + ". Close it, then press Ctrl+b a", popup.Workspace
		}
		return "Approval waiting: answer the popup in " + where, popup.Workspace
	}
	return "Close the open Herdr popup or menu, then press Ctrl+b a", ""
}

func openApproval(id string, mayClose func(approval.Popup) bool) error {
	return openReplacingPopup(id, map[string]string{"PDE_REQUEST_ID": id}, mayClose)
}

// A new request may close only an approval popup the user cannot see, one
// drawn in a workspace other than the focused one. A popup in sight reaches
// the new request on its own, and closing it could take a key the user meant
// for it.
func isOutOfSight(popup approval.Popup) bool {
	focused := findFocusedWorkspace().ID
	return focused != "" && popup.Workspace != focused
}

// The inbox key always replaces an approval popup, so it opens where the user is.
func allowEveryClose(approval.Popup) bool { return true }

// How long a closed approval popup gets to exit, and Herdr to drop its pane.
const (
	popupCloseWait = 2 * time.Second
	popupRetries   = 10
	popupRetryWait = 200 * time.Millisecond
)

// Opens the approval popup in the focused workspace, first closing an open
// approval popup when mayClose allows it, but never another tool's popup.
func openReplacingPopup(id string, env map[string]string, mayClose func(approval.Popup) bool) error {
	err := openPopup(id, env)
	if !isUIBusy(err) {
		return err
	}
	popup, loadErr := approval.LoadPopup()
	if loadErr != nil || !mayClose(popup) || !approval.ClosePopup(popup, popupCloseWait) {
		return err
	}
	// Herdr can still hold the closed popup's pane for a moment.
	for attempt := 0; attempt < popupRetries; attempt++ {
		if attempt > 0 {
			time.Sleep(popupRetryWait)
		}
		if err = openPopup(id, env); !isUIBusy(err) {
			return err
		}
	}
	return err
}

// Reports whether Herdr refused a popup because another one is open.
func isUIBusy(err error) bool {
	var refused *herdrError
	return errors.As(err, &refused) && refused.Code == "ui_busy"
}

// openPopup opens the approval popup with env set for its program; id only
// names the socket request.
func openPopup(id string, env map[string]string) error {
	output, err := exec.Command(herdrPath(), "status", "server").CombinedOutput()
	if err != nil {
		return err
	}
	socket := herdrSocket(string(output))
	if socket == "" {
		return errors.New("herdr socket unavailable")
	}
	// The herdr command has no option that opens a popup, so send the request
	// to Herdr's socket directly. plugin_id and entrypoint must match id and the
	// [[panes]] id in the plugin manifest that chezmoi deploys from
	// chezmoi/dot_local/share/pde/herdr-plugins/pde-approval/.
	return sendHerdr(socket, herdrRequest{ID: id, Method: "plugin.pane.open", Params: map[string]any{
		"plugin_id":  "pde.approval",
		"entrypoint": "approval",
		"placement":  "popup",
		"focus":      true,
		"env":        env,
	}})
}

// Reports whether request id can be loaded and still waits for an answer.
func isStillPending(id string) bool {
	current, err := approval.LoadRecord(id)
	if err != nil {
		return false
	}
	return current.State == approval.StatePending
}

// Requests share one marker per pane. The sidebar title stays while another
// undismissed request from that pane waits. The token stays while any request
// from it is pending, dismissed or not, because the inbox lists dismissed
// requests and other machines count the token. Callers save rec's new state
// first.
func clearRecordMarker(rec *approval.Record) {
	if rec.PaneID == "" {
		return
	}
	keepToken := false
	for _, other := range approval.Inbox() {
		if other.PaneID != rec.PaneID {
			continue
		}
		if other.ID != rec.ID && !other.Dismissed {
			return
		}
		keepToken = true
	}
	if keepToken {
		_, _ = herdrOutput("pane", "report-metadata", "--source", "pde.approval", rec.PaneID, "--clear-title")
		return
	}
	_ = reportMarker(rec.PaneID, false)
}

// markerToken marks a pane whose agent waits for an approval. Other machines
// read it with herdr pane list; they cannot use the title, because Herdr
// lists only the newest title any program reported for the pane.
const markerToken = "pde-approval"

// Shows or clears "Approval waiting" on the requesting agent's pane in the sidebar.
func reportMarker(pane string, pending bool) error {
	if pane == "" {
		return nil
	}
	args := []string{"pane", "report-metadata", "--source", "pde.approval", pane}
	if pending {
		args = append(args, "--title", "Approval waiting", "--token", markerToken+"=waiting", "--ttl-ms", fmt.Sprint(approval.Expiry.Milliseconds()))
	} else {
		args = append(args, "--clear-title", "--clear-token", markerToken)
	}
	_, err := herdrOutput(args...)
	return err
}

// Empty outside Herdr or when no Herdr agent runs the session. Herdr does not
// list a subagent's session. HERDR_PANE_ID does not help: OpenCode runs tools
// under one shared server, whose HERDR_PANE_ID is the pane that started it,
// often another agent's. An unknown agent is better than a wrong one.
func agentContext(session string) (pane, workspace, title string) {
	if os.Getenv("HERDR_ENV") != "1" {
		return "", "", ""
	}
	agent := findAgent(session)
	if agent.Pane == "" {
		return "", "", ""
	}
	return agent.Pane, workspaceLabel(agent.Workspace), agent.Title
}

func findAgent(session string) agentInfo {
	if session == "" {
		return agentInfo{}
	}
	output, err := herdrOutput("agent", "list")
	if err != nil {
		return agentInfo{}
	}
	var envelope struct {
		Result struct {
			Agents []struct {
				AgentSession struct {
					Value string `json:"value"`
				} `json:"agent_session"`
				PaneID        string `json:"pane_id"`
				WorkspaceID   string `json:"workspace_id"`
				TerminalTitle string `json:"terminal_title"`
			} `json:"agents"`
		} `json:"result"`
	}
	if json.Unmarshal(output, &envelope) != nil {
		return agentInfo{}
	}
	for _, item := range envelope.Result.Agents {
		if item.AgentSession.Value == session {
			return agentInfo{Pane: item.PaneID, Workspace: item.WorkspaceID, Title: item.TerminalTitle}
		}
	}
	return agentInfo{}
}

type herdrWorkspace struct {
	ID      string `json:"workspace_id"`
	Label   string `json:"label"`
	Focused bool   `json:"focused"`
}

// Empty when Herdr cannot be asked.
func listWorkspaces() []herdrWorkspace {
	output, err := herdrOutput("workspace", "list")
	if err != nil {
		return nil
	}
	return parseWorkspaces(output)
}

// parseWorkspaces reads herdr workspace list output; nil when it is not
// Herdr's JSON.
func parseWorkspaces(output []byte) []herdrWorkspace {
	var envelope struct {
		Result struct {
			Workspaces []herdrWorkspace `json:"workspaces"`
		} `json:"result"`
	}
	if json.Unmarshal(output, &envelope) != nil {
		return nil
	}
	return envelope.Result.Workspaces
}

// Workspace IDs such as "wX" mean nothing on screen, so the label is preferred.
func workspaceLabel(id string) string {
	for _, item := range listWorkspaces() {
		if item.ID == id && item.Label != "" {
			return item.Label
		}
	}
	return id
}

// The workspace Herdr has focused, where it opens a popup; empty when Herdr
// cannot say.
func findFocusedWorkspace() herdrWorkspace {
	for _, item := range listWorkspaces() {
		if item.Focused {
			return item
		}
	}
	return herdrWorkspace{}
}

// The label of the focused workspace, or its ID when it has none.
func focusedWorkspace() string {
	focused := findFocusedWorkspace()
	if focused.Label != "" {
		return focused.Label
	}
	return focused.ID
}

// The writer holds the request lock during lookups, so a stuck Herdr server
// must not stall it.
func herdrOutput(args ...string) ([]byte, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	return exec.CommandContext(ctx, herdrPath(), args...).Output()
}

func herdrSocket(output string) string {
	for _, line := range strings.Split(output, "\n") {
		if strings.HasPrefix(line, "socket:") {
			return strings.TrimSpace(strings.TrimPrefix(line, "socket:"))
		}
	}
	return ""
}

func sendHerdr(socket string, request herdrRequest) error {
	conn, err := net.Dial("unix", socket)
	if err != nil {
		return err
	}
	defer conn.Close()
	data, err := json.Marshal(request)
	if err != nil {
		return err
	}
	if _, err = fmt.Fprintf(conn, "%s\n", data); err != nil {
		return err
	}
	reply, err := bufio.NewReader(conn).ReadBytes('\n')
	if err != nil {
		return err
	}
	// Herdr refuses with an error object on an open connection, so a reply
	// alone does not mean the request worked.
	var answer struct {
		Error *herdrError `json:"error"`
	}
	if err := json.Unmarshal(reply, &answer); err != nil {
		return err
	}
	if answer.Error != nil {
		return answer.Error
	}
	return nil
}

func focusRequest(rec *approval.Record) {
	pane := findAgent(rec.SessionID).Pane
	if pane == "" {
		pane = rec.PaneID
	}
	if pane != "" {
		_ = exec.Command(herdrPath(), "agent", "focus", pane).Run()
	}
}

// Runs as pde-pr-approve --herdr-notify ID, started for a new, rerun
// dismissed or expired request. It saves which agent asked a pending
// request and opens the popup, or clears the pane marker of any other.
func notifyHerdr(id string) int {
	lockFile, err := approval.Lock(id)
	if err != nil {
		return exitFailed
	}
	rec, err := approval.LoadRecord(id)
	if err != nil {
		lockFile.Close()
		return exitFailed
	}
	pending := rec.State == approval.StatePending && !approval.Expired(rec)
	// Saved under the lock, because a save outside it could overwrite an
	// answer. A rerun finds the context already saved.
	if pending && rec.PaneID == "" {
		rec.PaneID, rec.Workspace, rec.SessionTitle = agentContext(rec.SessionID)
		if rec.PaneID != "" {
			if err := approval.SaveKeepingAge(rec); err != nil {
				lockFile.Close()
				return exitFailed
			}
		}
	}
	// Herdr can be slow, so the lock is not held while it is asked.
	lockFile.Close()
	if pending {
		notifyRequest(rec)
	} else {
		clearRecordMarker(rec)
	}
	return 0
}
