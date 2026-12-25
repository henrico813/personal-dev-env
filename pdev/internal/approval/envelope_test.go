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

// A Go adapter for tool "demo". Its payload has spaces and "<", which saving
// rewrites, so the hash must cover the payload as saved.
type demoAdapter struct{}

func (demoAdapter) Tool() string { return "demo" }

func (demoAdapter) PrepareRequest(context.Context, string, []byte, string) (Prepared, error) {
	card := Card{Tool: "Demo", Action: "add rules", Full: "+ a < b", Risk: RiskNormal, Phone: PhoneAsk}
	return Prepared{Payload: json.RawMessage(`{"add": ["a < b"]}`), Card: card}, nil
}

func (demoAdapter) Run(context.Context, RunInput) (RunResult, error) {
	return RunResult{}, errors.New("demoAdapter only prepares")
}

// Registers runner's program for tool "demo" and saves an approved envelope
// that demoAdapter prepared, in new state and config folders.
func createApproved(t *testing.T, runner execAdapter) *Envelope {
	t.Helper()
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	writeRegistryFile(t, "demo.json", `{"tool": "demo", "program": "`+runner.entry.Program+`"}`)
	env, err := LoadOrCreateEnvelope(demoAdapter{}, "add-rules", t.TempDir(), "req1", []byte(`{"add": "a < b"}`), false)
	if err != nil {
		t.Fatal(err)
	}
	env.State = StateApproved
	if err := SaveEnvelope(env); err != nil {
		t.Fatal(err)
	}
	return env
}

// An approved envelope runs its program once with the approved payload, and
// saves the key it replied. A second call reports ran earlier and starts nothing.
func TestEnvelopeRunsPayloadOnceKeepsResult(t *testing.T) {
	runner := writeProgram(t, `cat >> "$0.runs"; echo >> "$0.runs"; echo '{"protocol": 1, "exit": 0, "output": "added", "key": "app-31"}'`)
	createApproved(t, runner)

	first, _, err := RunApproved("req1", runner)
	second, _, _ := RunApproved("req1", runner)

	saved, _, loadErr := LoadEnvelope("req1")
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

// With retry set, only a run that failed with Unchanged may be prepared again.
// Any other saved run may have changed the tool, so a new request would let it
// change twice.
func TestRetryPreparesOnlyUnchangedFailures(t *testing.T) {
	cases := []struct {
		name      string
		state     string
		unchanged bool
		want      string
	}{
		{
			name:  "interrupted",
			state: StateInterrupted,
			want:  StateInterrupted,
		},
		{
			name:      "failed with unchanged",
			state:     StateRan,
			unchanged: true,
			want:      StatePending,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			env := createApproved(t, writeProgram(t, "true"))
			env.State, env.Exit, env.Unchanged = tc.state, 1, tc.unchanged
			if err := SaveEnvelope(env); err != nil {
				t.Fatal(err)
			}

			got, err := LoadOrCreateEnvelope(demoAdapter{}, "add-rules", env.Directory, "req1", []byte(`{"add": "a < b"}`), true)

			if err != nil {
				t.Fatal(err)
			}
			if got.State != tc.want {
				t.Errorf("state %q, want %q", got.State, tc.want)
			}
		})
	}
}

// The user approved one payload from one registered program. A payload
// changed after approval, an adapter the registry does not name, or a runner
// of another tool must leave the request approved and run nothing.
func TestRunApprovedChecksEnvelopeBeforeRun(t *testing.T) {
	cases := []struct {
		name   string
		change func(t *testing.T, env *Envelope, runner *execAdapter)
		want   Outcome
	}{
		{
			name: "payload edited without its hash",
			change: func(_ *testing.T, env *Envelope, _ *execAdapter) {
				env.Payload = json.RawMessage(`{"add":["a > b"]}`)
			},
			want: OutcomeRefused,
		},
		{
			name: "registry names another program",
			change: func(t *testing.T, _ *Envelope, _ *execAdapter) {
				writeRegistryFile(t, "demo.json", `{"tool": "demo", "program": "/srv/project/bin/new-adapter"}`)
			},
			want: OutcomeRefused,
		},
		{
			name: "envelope names the GitHub adapter",
			change: func(_ *testing.T, env *Envelope, _ *execAdapter) {
				env.Adapter = GitHubAdapter
			},
			want: OutcomeRefused,
		},
		{
			name: "runner of another tool",
			change: func(_ *testing.T, _ *Envelope, runner *execAdapter) {
				runner.entry.Tool = "other"
			},
			want: OutcomeFailed,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			runner := writeProgram(t, `echo run >> "$0.runs"; echo '{"protocol": 1, "exit": 0, "output": "added"}'`)
			env := createApproved(t, runner)
			tc.change(t, env, &runner)
			if err := env.writeFile(); err != nil {
				t.Fatal(err)
			}

			outcome, _, err := RunApproved("req1", runner)

			saved, _, loadErr := LoadEnvelope("req1")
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
			createApproved(t, runner)

			first, _, _ := RunApproved("req1", runner)
			second, _, _ := RunApproved("req1", runner)

			saved, _, err := LoadEnvelope("req1")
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

// A GitHub request file must run with a GitHub Runner and save its result. The
// hub and pde-sweep read this file themselves, so its folder and key names
// must stay as they are.
func TestRunApprovedRunsGitHubEnvelope(t *testing.T) {
	state := t.TempDir()
	t.Setenv("XDG_STATE_HOME", state)
	// Literal JSON, not a request saved with Write. A rename of the folder, or of
	// a key this run reads, then fails here even when Write and LoadEnvelope
	// change together.
	request := `{"id":"req1","state":"approved","version":1,"tool":"github","action":"create",` +
		`"adapter":"builtin:github","payload":{"args":["pr","create"]},` +
		// The SHA-256 of the payload's bytes as written above.
		`"payload_sha256":"2023ea57282c03be2fffe49fba3893598907c70f00536a7977470821d351e4b4"}`
	dir := filepath.Join(state, "pde", "approval")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "req1.json"), []byte(request), 0o600); err != nil {
		t.Fatal(err)
	}
	runner := &countingRunner{}

	outcome, _, err := RunApproved("req1", runner)

	saved, _, loadErr := LoadEnvelope("req1")
	if loadErr != nil {
		t.Fatal(loadErr)
	}
	ran := outcome == OutcomeRan
	ranOnce := runner.calls == 1
	savedRan := saved.State == StateRan
	savedOutput := saved.Output == "done\n"
	if !ran || !ranOnce || !savedRan || !savedOutput {
		t.Errorf("outcome %v (%v) after %d runs, saved %q with output %q, want ran once with done", outcome, err, runner.calls, saved.State, saved.Output)
	}
}
