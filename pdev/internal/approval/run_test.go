package approval

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// A fake GitHub Runner that counts its runs and returns err from each.
type countingRunner struct {
	calls int
	err   error
}

func (r *countingRunner) Tool() string { return GitHubTool }

func (r *countingRunner) Run(context.Context, RunInput) (RunResult, error) {
	r.calls++
	return RunResult{Output: "done\n"}, r.err
}

// A fake Runner that reports tool and sends on ran each time it runs.
type reportingRunner struct {
	tool string
	ran  chan struct{}
}

func (r reportingRunner) Tool() string { return r.tool }

func (r reportingRunner) Run(context.Context, RunInput) (RunResult, error) {
	r.ran <- struct{}{}
	return RunResult{}, nil
}

// Saves an approved request with id in a new state folder and returns the
// folder that holds approval-runs.log.
func saveApproved(t *testing.T, id string) string {
	t.Helper()
	state := t.TempDir()
	t.Setenv("XDG_STATE_HOME", state)
	if err := Save(Record{Shared: Shared{ID: id, State: StateApproved}, Args: []string{"pr", "ready", "12"}}); err != nil {
		t.Fatal(err)
	}
	return filepath.Join(state, "pde")
}

// The run log counts the real runs of each request ID. A rerun that only
// reports the saved result must add no line, or it would look like a new run.
func TestRunApprovedRerunReportsResultWithoutLogging(t *testing.T) {
	dir := saveApproved(t, "req1")
	runner := &countingRunner{}

	first, _, firstErr := RunApproved("req1", runner)
	second, result, secondErr := RunApproved("req1", runner)

	if firstErr != nil || secondErr != nil || first != OutcomeRan || second != OutcomeRanEarlier || result.Output != "done\n" {
		t.Fatalf("outcomes %v then %v with %q, errors %v and %v", first, second, result.Output, firstErr, secondErr)
	}
	log, err := os.ReadFile(filepath.Join(dir, "approval-runs.log"))
	if err != nil {
		t.Fatal(err)
	}
	lines := strings.Split(strings.TrimSpace(string(log)), "\n")
	if len(lines) != 1 || !strings.HasPrefix(lines[0], "req1 github ") {
		t.Errorf("run log %q, want one line for req1 and github", log)
	}
}

// A Runner error, such as a timeout, means the tool may already have
// changed. Running the request again could make the change twice.
func TestRunApprovedNeverRetriesRunnerError(t *testing.T) {
	saveApproved(t, "req2")
	runner := &countingRunner{err: errors.New("timed out")}

	first, _, err := RunApproved("req2", runner)
	second, _, _ := RunApproved("req2", runner)

	if first != OutcomeInterrupted || err == nil || second != OutcomeInterrupted || runner.calls != 1 {
		t.Errorf("outcomes %v (%v) then %v after %d runs, want interrupted twice after 1", first, err, second, runner.calls)
	}
}

// Answers hold the lock beside the request file while they change it. A run
// under another lock could run a request the user is declining at that moment.
func TestRunApprovedWaitsForRequestLock(t *testing.T) {
	cases := []struct {
		name string
		tool string
		// Saves approved request req1 and returns the file its answers lock.
		save func(t *testing.T) string
	}{
		{
			name: "record",
			tool: GitHubTool,
			save: func(t *testing.T) string {
				saveApproved(t, "req1")
				return recordPath("req1")
			},
		},
		{
			name: "envelope",
			tool: "demo",
			save: func(t *testing.T) string {
				createApproved(t, writeProgram(t, "exit 0"))
				return buildEnvelopePath("req1")
			},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			lock, err := lockPath(tc.save(t))
			if err != nil {
				t.Fatal(err)
			}
			runner := reportingRunner{tool: tc.tool, ran: make(chan struct{}, 2)}
			done := make(chan Outcome, 1)

			go func() {
				outcome, _, _ := RunApproved("req1", runner)
				done <- outcome
			}()

			// No wait proves a run never starts, but an unlocked run starts well within 200ms.
			select {
			case <-runner.ran:
				t.Fatal("runner ran while the request lock was held")
			case <-time.After(200 * time.Millisecond):
			}
			// Releasing the lock lets the waiting call run the request once.
			lock.Close()
			if outcome := <-done; outcome != OutcomeRan || len(runner.ran) != 1 {
				t.Errorf("outcome %v after %d runs, want ran after 1", outcome, len(runner.ran))
			}
		})
	}
}
