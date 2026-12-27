package cmd

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// Registers script as the adapter program of tool "tracker" in a new config
// folder and returns the program's path.
func registerTrackerProgram(t *testing.T, script string) string {
	t.Helper()
	config := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", config)
	program := approvaltest.WriteScript(t, t.TempDir(), "tracker-adapter", script)
	entry, err := json.Marshal(map[string]string{"tool": "tracker", "program": program})
	if err != nil {
		t.Fatal(err)
	}
	dir := filepath.Join(config, "pde", "approval-adapters.d")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "tracker.json"), entry, 0o600); err != nil {
		t.Fatal(err)
	}
	return program
}

// The tracker's program logs each run beside itself and replies that it made
// app-31.
const trackerScript = `echo "$1" >> "$0.runs"; echo '{"protocol": 1, "exit": 0, "output": "added", "key": "app-31"}'`

// Saves a request of tool "tracker" in state, with program as its adapter, as
// the program that files one leaves it.
func saveTrackerRecord(t *testing.T, id, program, state string) *approval.Record {
	t.Helper()
	payload := json.RawMessage(`{"add":["rule one"]}`)
	sum := sha256.Sum256(payload)
	rec := &approval.Record{
		Version:       approval.RecordVersion,
		ID:            id,
		Tool:          "tracker",
		Action:        "add-rules",
		Directory:     t.TempDir(),
		Adapter:       program,
		Payload:       payload,
		PayloadSHA256: hex.EncodeToString(sum[:]),
		State:         state,
	}
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
	return rec
}

// Returns the lines the tracker's program logged, one per run.
func readTrackerRuns(t *testing.T, program string) string {
	t.Helper()
	runs, err := os.ReadFile(program + ".runs")
	if err != nil && !os.IsNotExist(err) {
		t.Fatal(err)
	}
	return string(runs)
}

// Waits until a detached runner saves request id as ran, and returns the
// record.
func waitForRanRecord(t *testing.T, id string) *approval.Record {
	t.Helper()
	for deadline := time.Now().Add(15 * time.Second); time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		rec, err := approval.LoadRecord(id)
		if err != nil {
			t.Fatal(err)
		}
		if rec.State == approval.StateRan {
			return rec
		}
	}
	t.Fatalf("request %s was never saved as ran", id)
	return nil
}

// An approval can arrive hours after the agent's command stopped waiting, for
// a request of any tool. The runner must wait for it and then run the program
// the registry names for the record's tool, once, or the approved change is
// never made.
func TestRunnerRunsRegisteredProgramOnceApproved(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	program := registerTrackerProgram(t, trackerScript)
	poll := 10 * time.Millisecond
	approvaltest.Replace(t, &runnerPoll, poll)
	rec := saveTrackerRecord(t, approvaltest.MakeRecordID("late"), program, approval.StatePending)

	// Start the runner on the pending request and let it check the record a
	// few times.
	result := make(chan int, 1)
	go func() { result <- Main([]string{"pde-pr-approve", approval.RunnerFlag, rec.ID}) }()
	time.Sleep(5 * poll)

	// The runner must still wait, with nothing run, until the answer.
	select {
	case code := <-result:
		t.Fatalf("runner returned %d before the answer, want it to wait", code)
	default:
	}
	if runs := readTrackerRuns(t, program); runs != "" {
		t.Fatalf("program ran before the answer, runs %q", runs)
	}
	rec.State = approval.StateApproved
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	if code := approvaltest.Receive(t, result); code != 0 {
		t.Fatalf("runner returned %d, want 0", code)
	}
	saved, err := approval.LoadRecord(rec.ID)
	if err != nil {
		t.Fatal(err)
	}
	runs := readTrackerRuns(t, program)
	savedRan := saved.State == approval.StateRan
	savedKey := saved.Key == "app-31"
	ranOnce := runs == "run\n"
	if !savedRan || !savedKey || !ranOnce {
		t.Errorf("saved state %q with key %q after runs %q, want ran, app-31 and one run", saved.State, saved.Key, runs)
	}
}

// An approval that finds the runner gone starts a new one. It must be a copy
// of this program, the only one that runs a request of any tool, or the
// approved change waits for a rerun that may never come.
func TestStartOwnRunnerRunsApprovedRequest(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	program := registerTrackerProgram(t, trackerScript)
	rec := saveTrackerRecord(t, approvaltest.MakeRecordID("lost"), program, approval.StateApproved)
	// Callers hold the request lock, and the runner waits for it.
	lock, err := approval.Lock(rec.ID)
	if err != nil {
		t.Fatal(err)
	}

	startOwnRunner(rec)

	lock.Close()
	if rec.RunnerPID == 0 {
		t.Fatal("no runner was started")
	}
	// The runner is this test binary, which TestMain runs as pde-pr-approve.
	t.Cleanup(func() { _ = syscall.Kill(-rec.RunnerPID, syscall.SIGKILL) })
	saved := waitForRanRecord(t, rec.ID)
	runs := readTrackerRuns(t, program)
	savedKey := saved.Key == "app-31"
	ranOnce := runs == "run\n"
	if !savedKey || !ranOnce {
		t.Errorf("saved key %q after runs %q, want app-31 and one run", saved.Key, runs)
	}
}

// Copies the saved record of rec to the file a request named id would have,
// which is outside the state folder for an ID such as "../../planted".
func copyRecordFile(t *testing.T, state string, rec *approval.Record, id string) {
	t.Helper()
	folder := filepath.Join(state, "pde", "approval")
	saved, err := os.ReadFile(filepath.Join(folder, rec.ID+".json"))
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(folder, id+".json"), saved, 0o600); err != nil {
		t.Fatal(err)
	}
}

// An agent can write a record file anywhere, such as in its worktree, and
// mark it approved. If an ID with "../" reached that file, the runner would
// run a change nobody approved, so only an ID of the saved form is read.
func TestMainRefusesMalformedRecordID(t *testing.T) {
	valid := approvaltest.MakeRecordID("approved")
	ids := []struct {
		name string
		id   string
	}{
		{name: "path outside the state folder", id: "../../planted"},
		{name: "empty", id: ""},
		{name: "63 characters", id: valid[:63]},
		{name: "upper-case letter", id: "A" + valid[1:]},
	}
	modes := []struct {
		name string
		args []string
	}{
		{name: "runner", args: []string{"pde-pr-approve", approval.RunnerFlag}},
		{name: "answer", args: []string{"pde-pr-approve"}},
	}
	for _, mode := range modes {
		for _, tc := range ids {
			t.Run(mode.name+" "+tc.name, func(t *testing.T) {
				state := t.TempDir()
				t.Setenv("XDG_STATE_HOME", state)
				program := registerTrackerProgram(t, trackerScript)
				var output strings.Builder
				approvaltest.Replace[io.Writer](t, &stderr, &output)
				// An approved record waits in the file the malformed ID names.
				rec := saveTrackerRecord(t, valid, program, approval.StateApproved)
				copyRecordFile(t, state, rec, tc.id)

				code := Main(append(mode.args, tc.id))

				refused := code != 0
				saysWhy := strings.Contains(output.String(), "is not a request ID")
				runs := readTrackerRuns(t, program)
				ranAdapter := runs != ""
				if !refused || !saysWhy || ranAdapter {
					t.Errorf("exit %d with output %q after runs %q; want a nonzero exit, the ID error and no run", code, output.String(), runs)
				}
			})
		}
	}
}
