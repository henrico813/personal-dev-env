package cmd

import (
	"bufio"
	"encoding/json"
	"fmt"
	"maps"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// Inside Herdr, a new request must open the approval popup in front of the
// user. The herdr command has no option that opens a popup, so the program
// sends the request to Herdr's socket. It must ask for a focused popup and pass
// the request ID that the popup needs to find the request.
func TestHerdrPopupUsesSocketRequest(t *testing.T) {
	// A Unix socket in a temporary directory stands in for Herdr's.
	socket := filepath.Join(t.TempDir(), "herdr.sock")
	listener, err := net.Listen("unix", socket)
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	// The fake herdr CLI reports that socket for "herdr status server" and
	// ignores the other calls.
	approvaltest.FakeHerdr(t, `if [ "$1" = status ]; then echo socket: $HERDR_TEST_SOCKET; fi`)
	t.Setenv("HERDR_ENV", "1")
	t.Setenv("HERDR_TEST_SOCKET", socket)
	// notifyRequest opens the popup only for a request still waiting, so save
	// one.
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	rec := buildTrackerRecord("request-id", approval.StatePending)
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
	// Accept one request and reply, as Herdr does, so sendHerdr returns.
	received := make(chan map[string]any, 1)
	go func() {
		var message map[string]any
		defer func() { received <- message }()
		conn, err := listener.Accept()
		if err != nil {
			return
		}
		defer conn.Close()
		if json.NewDecoder(bufio.NewReader(conn)).Decode(&message) == nil {
			_, _ = conn.Write([]byte("{}\n"))
		}
	}()

	notifyRequest(rec)

	message := approvaltest.Receive(t, received)
	params, ok := message["params"].(map[string]any)
	if !ok {
		t.Fatal("missing params")
	}
	if message["method"] != "plugin.pane.open" || params["placement"] != "popup" || params["focus"] != true {
		t.Fatalf("request = %#v", message)
	}
	env, ok := params["env"].(map[string]any)
	namesRequest := env["PDE_REQUEST_ID"] == approvaltest.MakeRecordID("request-id")
	if !ok || !namesRequest {
		t.Fatalf("env = %#v", params["env"])
	}
}

// An agent on another computer asked for approval. The owner's Herdr,
// attached to that computer, showed only "Approval is waiting", and the
// popup was drawn there, out of sight, so merges stayed blocked. The
// notification must name the computer, and the workspace the popup opened
// in: Herdr's focused one, not the agent's.
func TestNotificationNamesComputerAndPopupWorkspace(t *testing.T) {
	host, err := os.Hostname()
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	rec := buildTrackerRecord("request-id", approval.StatePending)
	rec.Workspace = "agent-app"
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
	// Herdr's socket opens the popup.
	socket := filepath.Join(t.TempDir(), "herdr.sock")
	listener, err := net.Listen("unix", socket)
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	go func() {
		conn, err := listener.Accept()
		if err != nil {
			return
		}
		defer conn.Close()
		if _, err := bufio.NewReader(conn).ReadBytes('\n'); err == nil {
			_, _ = conn.Write([]byte("{}\n"))
		}
	}()
	// The fake herdr reports the socket and lists the agent's workspace
	// before the focused one, and logs every call.
	log := approvaltest.FakeHerdr(t, `echo "$*" >> "$log"
case "$1 $2" in
"status server") echo socket: $HERDR_TEST_SOCKET ;;
"workspace list") echo '{"result":{"workspaces":[{"workspace_id":"w1","label":"agent-app","focused":false},{"workspace_id":"w3","label":"review","focused":true}]}}' ;;
esac`)
	t.Setenv("HERDR_ENV", "1")
	t.Setenv("HERDR_TEST_SOCKET", socket)

	notifyRequest(rec)

	calls, _ := os.ReadFile(log)
	want := "notification show Approval on " + host + " --body Answer the popup in review"
	if !strings.Contains(string(calls), want) {
		t.Fatalf("notification is not %q: %q", want, calls)
	}
}

// Every tool's requests reach the same Herdr client. The title must name the
// tool, or the user cannot tell one tool's request from another's.
func TestNotificationTitleNamesToolAndComputer(t *testing.T) {
	host, err := os.Hostname()
	if err != nil {
		t.Fatal(err)
	}

	got := notificationTitle(approval.Card{Tool: "Tracker"})

	if want := "Tracker approval on " + host; got != want {
		t.Fatalf("notificationTitle() = %q, want %q", got, want)
	}
}

// Herdr shows one popup at a time, so another tool's popup in another
// workspace blocks every approval. Closing it could lose the user's unsaved
// work, so the inbox must leave it open, say where it is and go there.
func TestInboxMovesToOtherToolsPopup(t *testing.T) {
	// This test process stands in for comment review, open in workspace w1G.
	popup := fmt.Sprintf(`{"pid":%d,"workspace_id":"w1G","name":"Comment review"}`, os.Getpid())

	code, calls := openInboxWhileHerdrRefuses(t, popup)

	wantBody := "Comment review is open in docs. Close it, then press Ctrl+b a"
	if code != 1 {
		t.Errorf("exit = %d, want 1", code)
	}
	if !strings.Contains(calls, "workspace focus w1G") {
		t.Errorf("did not move to w1G: %q", calls)
	}
	if !strings.Contains(calls, "notification show Approval --body "+wantBody) {
		t.Errorf("notification does not say %q: %q", wantBody, calls)
	}
}

// An approval popup left open in a workspace the user had left once blocked
// Ctrl+b a for 15 minutes while three requests waited unseen. The inbox must
// close that popup, forget its marker and open its own on the waiting request.
func TestInboxClosesOpenApprovalPopup(t *testing.T) {
	state := t.TempDir()
	t.Setenv("XDG_STATE_HOME", state)
	discardStderr(t)
	if err := buildTrackerRecord("waiting", approval.StatePending).SaveChange(); err != nil {
		t.Fatal(err)
	}
	popup := startApprovalPopup(t, "w1G")
	opened := startHerdrRefusingOnce(t)

	code := openInbox()

	if code != 0 {
		t.Errorf("exit = %d, want 0", code)
	}
	if approval.IsApprovalPopup(popup) {
		t.Error("the old approval popup is still running")
	}
	if got := approvaltest.Receive(t, opened); got != approvaltest.MakeRecordID("waiting") {
		t.Errorf("new popup shows %q, want the waiting request", got)
	}
	if _, err := approval.LoadPopup(); err == nil {
		t.Error("the closed popup's marker is still saved")
	}
}

// A new request once opened its popup in the workspace the user was in, and
// the user then moved away; later requests waited behind a popup out of
// sight. A new request must close an approval popup the user cannot see, but
// leave one in the focused workspace, which reaches the request on its own.
func TestNotifyRequestClosesOnlyHiddenPopup(t *testing.T) {
	tests := []struct {
		name      string
		popupIn   string
		wantClose bool
	}{
		{
			name:      "popup in another workspace",
			popupIn:   "w1",
			wantClose: true,
		},
		{
			name:      "popup in the focused workspace",
			popupIn:   "w3",
			wantClose: false,
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			t.Setenv("HERDR_ENV", "1")
			rec := buildTrackerRecord("new", approval.StatePending)
			if err := rec.SaveChange(); err != nil {
				t.Fatal(err)
			}
			popup := startApprovalPopup(t, tt.popupIn)
			_ = startHerdrRefusingOnce(t)

			notifyRequest(rec)

			closed := !approval.IsApprovalPopup(popup)
			if closed != tt.wantClose {
				t.Errorf("popup closed = %v, want %v", closed, tt.wantClose)
			}
		})
	}
}

// Starts a process that runs with the approval popup's flag, as Herdr runs
// the popup, and saves it as the open popup in workspace.
func startApprovalPopup(t *testing.T, workspace string) approval.Popup {
	t.Helper()
	// The trailing no-op command keeps sh from replacing itself with sleep,
	// which would drop the flag from the process's arguments.
	cmd := exec.Command("sh", "-c", "sleep 30; :", approval.PopupFlag)
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	// Waiting reaps the closed process, as Herdr does, so it does not linger.
	go func() { _ = cmd.Wait() }()
	t.Cleanup(func() { _ = cmd.Process.Kill() })
	popup := approval.Popup{PID: cmd.Process.Pid, Workspace: workspace}
	if err := approval.SavePopup(popup); err != nil {
		t.Fatal(err)
	}
	return popup
}

// A fake Herdr that refuses the first popup as busy and opens the next one,
// sending its PDE_REQUEST_ID on the returned channel. It focuses workspace
// w3 of w1 and w3.
func startHerdrRefusingOnce(t *testing.T) <-chan string {
	t.Helper()
	socket := filepath.Join(t.TempDir(), "herdr.sock")
	listener, err := net.Listen("unix", socket)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { listener.Close() })
	opened := make(chan string, 1)
	go func() {
		for refused := false; ; refused = true {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			var message struct {
				Params struct {
					Env map[string]string `json:"env"`
				} `json:"params"`
			}
			_ = json.NewDecoder(conn).Decode(&message)
			if !refused {
				_, _ = conn.Write([]byte(`{"error":{"code":"ui_busy","message":"a popup pane is already open"}}` + "\n"))
			} else {
				_, _ = conn.Write([]byte("{}\n"))
				opened <- message.Params.Env["PDE_REQUEST_ID"]
			}
			conn.Close()
		}
	}()
	approvaltest.FakeHerdr(t, `case "$1 $2" in
"status server") echo socket: $HERDR_TEST_SOCKET ;;
"workspace list") echo '{"result":{"workspaces":[{"workspace_id":"w1","focused":false},{"workspace_id":"w3","focused":true}]}}' ;;
esac`)
	t.Setenv("HERDR_TEST_SOCKET", socket)
	return opened
}

// Herdr can kill a popup before it removes its file. The inbox must ignore
// that file, or it sends the user to an empty workspace.
func TestKilledPopupFileIsIgnored(t *testing.T) {
	popup := fmt.Sprintf(`{"pid":%d,"workspace_id":"w1G","name":"Comment review"}`, deadPID(t))

	code, calls := openInboxWhileHerdrRefuses(t, popup)

	wantBody := "Close the open Herdr popup or menu, then press Ctrl+b a"
	if code != 1 {
		t.Errorf("exit = %d, want 1", code)
	}
	if strings.Contains(calls, "workspace focus w1G") {
		t.Errorf("moved to the killed popup's workspace: %q", calls)
	}
	if !strings.Contains(calls, "notification show Approval --body "+wantBody) {
		t.Errorf("notification does not say %q: %q", wantBody, calls)
	}
}

// Runs the inbox with one request waiting while Herdr refuses its popup as
// busy, and returns the exit code and every herdr call. Herdr labels
// workspace w1G "docs".
func openInboxWhileHerdrRefuses(t *testing.T, popup string) (code int, calls string) {
	t.Helper()
	state := t.TempDir()
	t.Setenv("XDG_STATE_HOME", state)
	discardStderr(t)
	if err := buildTrackerRecord("waiting", approval.StatePending).SaveChange(); err != nil {
		t.Fatal(err)
	}
	// Other tools write this JSON, so a renamed key or moved file must fail.
	popupFile := filepath.Join(state, "pde", "approval", "open-popup")
	if err := os.WriteFile(popupFile, []byte(popup), 0o600); err != nil {
		t.Fatal(err)
	}
	// Herdr's socket refuses the popup as it does while another one is open.
	socket := filepath.Join(t.TempDir(), "herdr.sock")
	listener, err := net.Listen("unix", socket)
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	go func() {
		conn, err := listener.Accept()
		if err != nil {
			return
		}
		defer conn.Close()
		if _, err := bufio.NewReader(conn).ReadBytes('\n'); err == nil {
			_, _ = conn.Write([]byte(`{"id":"waiting","error":{"code":"ui_busy","message":"a popup pane is already open"}}` + "\n"))
		}
	}()
	// The fake herdr CLI reports the socket and the workspace's label, and
	// logs every call.
	log := approvaltest.FakeHerdr(t, `echo "$*" >> "$log"
case "$1 $2" in
"status server") echo socket: $HERDR_TEST_SOCKET ;;
"workspace list") echo '{"result":{"workspaces":[{"workspace_id":"w1G","label":"docs"}]}}' ;;
esac`)
	t.Setenv("HERDR_TEST_SOCKET", socket)

	code = openInbox()

	output, _ := os.ReadFile(log)
	return code, string(output)
}

// Ctrl+b a once said "No approvals waiting" while a request waited on
// another machine, and merges stayed blocked. With a saved machine, the
// inbox must still open a request waiting here first, and only with none
// here ask the popup to check the other machines.
func TestInboxPopupChecksOtherMachines(t *testing.T) {
	tests := []struct {
		name    string
		waiting bool
		wantEnv map[string]any
	}{
		{"request here", true, map[string]any{"PDE_REQUEST_ID": approvaltest.MakeRecordID("waiting")}},
		{"none here", false, map[string]any{"PDE_CHECK_MACHINES": "1"}},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			if tt.waiting {
				if err := buildTrackerRecord("waiting", approval.StatePending).SaveChange(); err != nil {
					t.Fatal(err)
				}
			}
			// A Unix socket stands in for Herdr's and accepts the popup.
			socket := filepath.Join(t.TempDir(), "herdr.sock")
			listener, err := net.Listen("unix", socket)
			if err != nil {
				t.Fatal(err)
			}
			defer listener.Close()
			received := make(chan map[string]any, 1)
			go func() {
				var message map[string]any
				defer func() { received <- message }()
				conn, err := listener.Accept()
				if err != nil {
					return
				}
				defer conn.Close()
				if json.NewDecoder(bufio.NewReader(conn)).Decode(&message) == nil {
					_, _ = conn.Write([]byte("{}\n"))
				}
			}()
			// The fake herdr reports the socket and one saved, enabled machine.
			approvaltest.FakeHerdr(t, `case "$*" in
"status server") echo socket: $HERDR_TEST_SOCKET ;;
"machine list --json") echo '[{"id":"id-office","label":"Office","enabled":true}]' ;;
esac`)
			t.Setenv("HERDR_TEST_SOCKET", socket)

			code := openInbox()

			message := approvaltest.Receive(t, received)
			params, _ := message["params"].(map[string]any)
			env, _ := params["env"].(map[string]any)
			if code != 0 {
				t.Errorf("exit = %d, want 0", code)
			}
			if !maps.Equal(env, tt.wantEnv) {
				t.Errorf("popup env = %#v, want %#v", env, tt.wantEnv)
			}
		})
	}
}

// With nothing waiting here and no other machine saved, Ctrl+b a must still
// show a notification, or the key seems to do nothing. Its title names no
// tool, since the inbox serves the requests of every tool.
func TestInboxNotifiesWhenNothingWaits(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The fake herdr lists no saved machine and logs every call.
	log := approvaltest.FakeHerdr(t, `echo "$*" >> "$log"`)

	code := openInbox()

	calls, _ := os.ReadFile(log)
	want := "notification show Approval --body No approvals waiting\n"
	if code != 0 {
		t.Errorf("exit = %d, want 0", code)
	}
	if !strings.Contains(string(calls), want) {
		t.Errorf("herdr calls = %q, want %q", calls, want)
	}
}

// Herdr runs Ctrl+b a with its server's PATH. On a computer whose Herdr
// started without ~/.local/bin on PATH, the inbox could not find herdr and
// showed nothing, so a dismissed request could not be reopened. The inbox
// must use the herdr installed beside it.
func TestInboxFindsHerdrBesideItself(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	rec := buildTrackerRecord("dismissed", approval.StatePending)
	rec.Dismissed = true
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
	// A Unix socket stands in for Herdr's and accepts the popup.
	socket := filepath.Join(t.TempDir(), "herdr.sock")
	listener, err := net.Listen("unix", socket)
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	received := make(chan map[string]any, 1)
	go func() {
		var message map[string]any
		defer func() { received <- message }()
		conn, err := listener.Accept()
		if err != nil {
			return
		}
		defer conn.Close()
		if json.NewDecoder(bufio.NewReader(conn)).Decode(&message) == nil {
			_, _ = conn.Write([]byte("{}\n"))
		}
	}()
	// herdr is beside the program, as both are in ~/.local/bin, and PATH
	// has no herdr.
	bin := t.TempDir()
	approvaltest.WriteScript(t, bin, "herdr", `if [ "$1" = status ]; then echo socket: $HERDR_TEST_SOCKET; fi`)
	approvaltest.Replace(t, &thisProgram, func() (string, error) { return filepath.Join(bin, "pde-pr-approve"), nil })
	t.Setenv("PATH", t.TempDir())
	t.Setenv("HERDR_TEST_SOCKET", socket)

	code := openInbox()

	if code != 0 {
		t.Fatalf("exit = %d, want 0", code)
	}
	if message := approvaltest.Receive(t, received); message["method"] != "plugin.pane.open" {
		t.Fatalf("request = %#v", message)
	}
}

// One agent pane can ask twice; answering one request must not hide that
// the other is still waiting.
func TestMarkerStaysWhileSamePaneWaits(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The fake herdr logs each call, so the test can see marker changes.
	log := approvaltest.FakeHerdr(t, `echo "$*" >> "$log"`)
	for _, name := range []string{"first", "second"} {
		rec := buildTrackerRecord(name, approval.StatePending)
		rec.PaneID = "w1:p2"
		if err := rec.SaveChange(); err != nil {
			t.Fatal(err)
		}
	}

	saveAnswer(approvaltest.MakeRecordID("first"), approval.ChoiceNo, approval.AnsweredTerminal)
	afterFirst, _ := os.ReadFile(log)
	saveAnswer(approvaltest.MakeRecordID("second"), approval.ChoiceNo, approval.AnsweredTerminal)
	afterSecond, _ := os.ReadFile(log)

	if len(afterFirst) != 0 {
		t.Fatalf("marker changed while a request still waits: %q", afterFirst)
	}
	if !strings.Contains(string(afterSecond), "pane report-metadata --source pde.approval w1:p2 --clear-title") {
		t.Fatalf("marker not cleared after the last answer: %q", afterSecond)
	}
}
