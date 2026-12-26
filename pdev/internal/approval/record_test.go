package approval

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"slices"
	"testing"
	"time"
)

// The hub, pde-sweep and glimmer read request files by these keys, and a
// record saved by an older build must still load. Renaming a field must keep
// its key.
func TestRecordKeepsJSONKeys(t *testing.T) {
	rec := Record{
		Version:       RecordVersion,
		ID:            "id",
		Tool:          "demo",
		Action:        "add-rules",
		Directory:     "dir",
		Created:       time.Now(),
		Adapter:       "/srv/project/bin/demo-adapter",
		Payload:       json.RawMessage(`{}`),
		PayloadSHA256: "hash",
		Card:          Card{Full: "full"},
		Updated:       time.Now(),
		State:         StatePending,
		Exit:          1,
		Output:        "out",
		Key:           "app-31",
		URL:           "https://tracker.example/app-31",
		Verified:      true,
		Unchanged:     true,
		MoshiPID:      1,
		RunnerPID:     1,
		Dismissed:     true,
		MoshiError:    "err",
		SessionID:     "ses",
		SessionTitle:  "title",
		Workspace:     "ws",
		PaneID:        "p",
	}

	data, err := json.Marshal(rec)
	if err != nil {
		t.Fatal(err)
	}
	var keys map[string]json.RawMessage
	if err := json.Unmarshal(data, &keys); err != nil {
		t.Fatal(err)
	}

	want := []string{
		"action",
		"adapter",
		"card",
		"created",
		"directory",
		"dismissed",
		"exit_code",
		"id",
		"key",
		"moshi_error",
		"moshi_pid",
		"output",
		"pane_id",
		"payload",
		"payload_sha256",
		"runner_pid",
		"session_id",
		"session_title",
		"state",
		"tool",
		"unchanged",
		"updated",
		"url",
		"verified",
		"version",
		"workspace",
	}
	var got []string
	for key := range keys {
		got = append(got, key)
	}
	slices.Sort(got)
	if !slices.Equal(got, want) {
		t.Errorf("record keys = %v, want %v", got, want)
	}
}

// A request file from before records had a version, or one a newer pdev
// saved, may hold fields this build would misread. It must not load, so no
// screen answers it and nothing runs it.
func TestLoadRecordRefusesOtherVersions(t *testing.T) {
	cases := []struct {
		name      string
		file      string
		wantNewer bool
	}{
		{
			name: "no version",
			file: `{"id": "req1", "state": "approved", "args": ["pr", "merge", "12"]}`,
		},
		{
			name:      "newer version",
			file:      `{"id": "req1", "state": "approved", "version": 2, "card": "moved"}`,
			wantNewer: true,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			if err := os.MkdirAll(stateDir(), 0o700); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(buildRecordPath("req1"), []byte(tc.file), 0o600); err != nil {
				t.Fatal(err)
			}

			rec, err := LoadRecord("req1")

			var newer *NewerVersion
			loaded := rec != nil
			failed := err != nil
			gotWantedKind := errors.As(err, &newer) == tc.wantNewer
			if loaded || !failed || !gotWantedKind {
				t.Errorf("LoadRecord() = %v, %v, want an error, a *NewerVersion one only for a newer file", rec, err)
			}
			if queue := Inbox(); len(queue) != 0 {
				t.Errorf("inbox lists %d requests, want none", len(queue))
			}
		})
	}
}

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

// The request file every demo request files.
const demoRequest = `{"add": "a < b"}`

// Registers runner's program for tool "demo" and saves an approved record
// that demoAdapter prepared, in new state and config folders.
func createApproved(t *testing.T, runner execAdapter) *Record {
	t.Helper()
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	writeRegistryFile(t, "demo.json", `{"tool": "demo", "program": "`+runner.entry.Program+`"}`)
	rec, err := LoadOrCreateRecord(demoAdapter{}, "add-rules", t.TempDir(), []byte(demoRequest), false)
	if err != nil {
		t.Fatal(err)
	}
	rec.State = StateApproved
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
	return rec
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
			rec := createApproved(t, writeProgram(t, "true"))
			rec.State, rec.Exit, rec.Unchanged = tc.state, 1, tc.unchanged
			if err := rec.SaveChange(); err != nil {
				t.Fatal(err)
			}

			got, err := LoadOrCreateRecord(demoAdapter{}, "add-rules", rec.Directory, []byte(demoRequest), true)

			if err != nil {
				t.Fatal(err)
			}
			if got.State != tc.want {
				t.Errorf("state %q, want %q", got.State, tc.want)
			}
		})
	}
}
