package approval

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// A fake Runner for tool "demo" that counts its runs and returns err from each.
type countingRunner struct {
	calls int
	err   error
}

func (r *countingRunner) Tool() string { return "demo" }

func (r *countingRunner) Run(context.Context, RunInput) (RunResult, error) {
	r.calls++
	return RunResult{Output: "done\n"}, r.err
}

// A fake Runner for tool "demo" that sends on ran each time it runs.
type reportingRunner struct {
	ran chan struct{}
}

func (r reportingRunner) Tool() string { return "demo" }

func (r reportingRunner) Run(context.Context, RunInput) (RunResult, error) {
	r.ran <- struct{}{}
	return RunResult{}, nil
}

// Saves an approved request of tool "demo" with id in new state and config
// folders, and returns the folder that holds approval-runs.log.
func saveApproved(t *testing.T, id string) string {
	t.Helper()
	state := t.TempDir()
	t.Setenv("XDG_STATE_HOME", state)
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	writeRegistryFile(t, "demo.json", `{"tool": "demo", "program": "/srv/project/bin/demo-adapter"}`)
	payload := json.RawMessage(`{"add":["rule one"]}`)
	rec := &Record{
		Version:       RecordVersion,
		ID:            id,
		Tool:          "demo",
		Action:        "add-rules",
		Adapter:       "/srv/project/bin/demo-adapter",
		Payload:       payload,
		PayloadSHA256: hashSHA256(payload),
		State:         StateApproved,
	}
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
	return filepath.Join(state, "pde")
}

// The run log counts the real runs of each request ID. A rerun that only
// reports the saved result must add no line, or it would look like a new run.
func TestRunApprovedRerunReportsResultWithoutLogging(t *testing.T) {
	dir := saveApproved(t, makeTestID("req1"))
	runner := &countingRunner{}

	first, _, firstErr := RunApproved(makeTestID("req1"), runner)
	second, result, secondErr := RunApproved(makeTestID("req1"), runner)

	if firstErr != nil || secondErr != nil || first != OutcomeRan || second != OutcomeRanEarlier || result.Output != "done\n" {
		t.Fatalf("outcomes %v then %v with %q, errors %v and %v", first, second, result.Output, firstErr, secondErr)
	}
	log, err := os.ReadFile(filepath.Join(dir, "approval-runs.log"))
	if err != nil {
		t.Fatal(err)
	}
	lines := strings.Split(strings.TrimSpace(string(log)), "\n")
	loggedOnce := len(lines) == 1
	loggedDemoRun := strings.HasPrefix(lines[0], makeTestID("req1")+" demo ")
	if !loggedOnce || !loggedDemoRun {
		t.Errorf("run log %q, want one line for req1 and demo", log)
	}
}

// A Runner error, such as a timeout, means the tool may already have
// changed. Running the request again could make the change twice.
func TestRunApprovedNeverRetriesRunnerError(t *testing.T) {
	saveApproved(t, makeTestID("req2"))
	runner := &countingRunner{err: errors.New("timed out")}

	first, _, err := RunApproved(makeTestID("req2"), runner)
	second, _, _ := RunApproved(makeTestID("req2"), runner)

	if first != OutcomeInterrupted || err == nil || second != OutcomeInterrupted || runner.calls != 1 {
		t.Errorf("outcomes %v (%v) then %v after %d runs, want interrupted twice after 1", first, err, second, runner.calls)
	}
}

// The popup and the phone question hold Lock while they save an answer. A run
// under another lock could run a request the user is declining at that moment.
func TestRunApprovedWaitsForRecordLock(t *testing.T) {
	saveApproved(t, makeTestID("req3"))
	runner := reportingRunner{ran: make(chan struct{}, 2)}
	lock, err := Lock(makeTestID("req3"))
	if err != nil {
		t.Fatal(err)
	}
	done := make(chan Outcome, 1)

	go func() {
		outcome, _, _ := RunApproved(makeTestID("req3"), runner)
		done <- outcome
	}()

	// No wait proves a run never starts, but an unlocked run starts well within 200ms.
	select {
	case <-runner.ran:
		t.Fatal("runner ran while the record lock was held")
	case <-time.After(200 * time.Millisecond):
	}
	// Releasing the lock lets the waiting call run the request once.
	lock.Close()
	outcome := <-done
	outcomeRan := outcome == OutcomeRan
	ranOnce := len(runner.ran) == 1
	if !outcomeRan || !ranOnce {
		t.Errorf("outcome %v after %d runs, want ran after 1", outcome, len(runner.ran))
	}
}

// An approved record runs its program once with the approved payload, and
// saves the key it replied. A second call reports ran earlier and starts nothing.
func TestRunApprovedRunsOnceKeepsResult(t *testing.T) {
	runner := writeProgram(t, `cat >> "$0.runs"; echo >> "$0.runs"; echo '{"protocol": 1, "exit": 0, "output": "added", "key": "app-31"}'`)
	rec := createApproved(t, runner)

	first, _, err := RunApproved(rec.ID, runner)
	second, _, _ := RunApproved(rec.ID, runner)

	saved, loadErr := LoadRecord(rec.ID)
	if loadErr != nil {
		t.Fatal(loadErr)
	}
	runs, _ := os.ReadFile(runner.entry.Program + ".runs")
	ranFirst := first == OutcomeRan
	reportedEarlierRun := second == OutcomeRanEarlier
	savedRan := saved.State == StateRan
	savedKey := saved.Key == "app-31"
	if !ranFirst || !reportedEarlierRun || !savedRan || !savedKey {
		t.Errorf("outcomes %v (%v) then %v, saved %q with key %q, want ran then ran earlier with key app-31", first, err, second, saved.State, saved.Key)
	}
	// Saving escapes "<", so the program gets the payload as saved.
	ranOnce := strings.Count(string(runs), "\n") == 1
	gotSavedPayload := strings.Contains(string(runs), `"payload":{"add":["a \u003c b"]}`)
	if !ranOnce || !gotSavedPayload {
		t.Errorf("program got %q, want the approved payload once", runs)
	}
}

// The user approved one payload from one registered program. A payload
// changed after approval, an adapter the registry does not name, or a runner
// of another tool must leave the request approved and run nothing.
func TestRunApprovedChecksRecordBeforeRun(t *testing.T) {
	cases := []struct {
		name   string
		change func(t *testing.T, rec *Record, runner *execAdapter)
		want   Outcome
	}{
		{
			name: "payload edited without its hash",
			change: func(_ *testing.T, rec *Record, _ *execAdapter) {
				rec.Payload = json.RawMessage(`{"add":["a > b"]}`)
			},
			want: OutcomeRefused,
		},
		{
			name: "registry names another program",
			change: func(t *testing.T, _ *Record, _ *execAdapter) {
				writeRegistryFile(t, "demo.json", `{"tool": "demo", "program": "/srv/project/bin/new-adapter"}`)
			},
			want: OutcomeRefused,
		},
		{
			name: "record saved before its tool had a registry file",
			change: func(_ *testing.T, rec *Record, _ *execAdapter) {
				rec.Adapter = "demo-adapter"
			},
			want: OutcomeRefused,
		},
		{
			name: "runner of another tool",
			change: func(_ *testing.T, _ *Record, runner *execAdapter) {
				runner.entry.Tool = "other"
			},
			want: OutcomeFailed,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			runner := writeProgram(t, `echo run >> "$0.runs"; echo '{"protocol": 1, "exit": 0, "output": "added"}'`)
			rec := createApproved(t, runner)
			tc.change(t, rec, &runner)
			if err := Write(rec); err != nil {
				t.Fatal(err)
			}

			outcome, _, err := RunApproved(rec.ID, runner)

			saved, loadErr := LoadRecord(rec.ID)
			if loadErr != nil {
				t.Fatal(loadErr)
			}
			gotWantedOutcome := outcome == tc.want
			stayedApproved := saved.State == StateApproved
			if !gotWantedOutcome || !stayedApproved {
				t.Errorf("outcome %v (%v), saved state %q, want %v and still approved", outcome, err, saved.State, tc.want)
			}
			if _, err := os.Stat(runner.entry.Program + ".runs"); !errors.Is(err, os.ErrNotExist) {
				t.Errorf("program ran (%v), want no run", err)
			}
		})
	}
}

// A run that times out, or fails without saying the tool is unchanged, may
// already have changed the tool. It must be saved as
// interrupted, so no later call runs it again.
func TestRunApprovedInterruptsUntrustedRuns(t *testing.T) {
	runTimeout = 500 * time.Millisecond
	t.Cleanup(func() { runTimeout = 10 * time.Minute })
	cases := []struct {
		name   string
		script string
	}{
		{
			name:   "times out",
			script: `sleep 10; echo '{"protocol": 1, "exit": 0, "output": "added"}'`,
		},
		{
			name:   "failed without unchanged",
			script: `echo '{"protocol": 1, "exit": 1, "output": "lost connection"}'`,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			runner := writeProgram(t, tc.script)
			rec := createApproved(t, runner)

			first, _, _ := RunApproved(rec.ID, runner)
			second, _, _ := RunApproved(rec.ID, runner)

			saved, err := LoadRecord(rec.ID)
			if err != nil {
				t.Fatal(err)
			}
			interruptedFirst := first == OutcomeInterrupted
			interruptedSecond := second == OutcomeInterrupted
			savedInterrupted := saved.State == StateInterrupted
			if !interruptedFirst || !interruptedSecond || !savedInterrupted {
				t.Errorf("outcomes %v then %v, saved state %q, want interrupted", first, second, saved.State)
			}
		})
	}
}
