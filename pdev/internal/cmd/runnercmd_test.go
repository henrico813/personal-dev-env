package cmd

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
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

// An approval can arrive hours after the agent's command stopped waiting, for
// a request of any tool. The runner must then run the program the registry
// names for the record's tool, once, or the approved change is never made.
func TestRunnerRunsRegisteredProgramOnceApproved(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The tracker's program logs each run and replies that it made app-31.
	program := registerTrackerProgram(t, `echo "$1" >> "$0.runs"; echo '{"protocol": 1, "exit": 0, "output": "added", "key": "app-31"}'`)
	approvaltest.Replace(t, &runnerPoll, 10*time.Millisecond)
	payload := json.RawMessage(`{"add":["rule one"]}`)
	sum := sha256.Sum256(payload)
	rec := &approval.Record{
		Version:       approval.RecordVersion,
		ID:            "late",
		Tool:          "tracker",
		Action:        "add-rules",
		Directory:     t.TempDir(),
		Adapter:       program,
		Payload:       payload,
		PayloadSHA256: hex.EncodeToString(sum[:]),
		State:         approval.StatePending,
	}
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	// Start the runner on the pending request, then approve it.
	result := make(chan int, 1)
	go func() { result <- Main([]string{"pde-pr-approve", approval.RunnerFlag, rec.ID}) }()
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
	runs, _ := os.ReadFile(program + ".runs")
	savedRan := saved.State == approval.StateRan
	savedKey := saved.Key == "app-31"
	ranOnce := string(runs) == "run\n"
	if !savedRan || !savedKey || !ranOnce {
		t.Errorf("saved state %q with key %q after runs %q, want ran, app-31 and one run", saved.State, saved.Key, runs)
	}
}
