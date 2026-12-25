package approval

import (
	"encoding/json"
	"slices"
	"testing"
	"time"
)

// The hub's requests command and pde-sweep read a saved request by these key
// names. A renamed key also drops that field from requests an older build
// saved.
func TestRecordKeepsJSONKeys(t *testing.T) {
	rec := Record{
		Shared: Shared{
			ID:           "id",
			Directory:    "dir",
			Created:      time.Now(),
			Updated:      time.Now(),
			State:        StatePending,
			Exit:         1,
			Output:       "out",
			MoshiPID:     1,
			RunnerPID:    1,
			Dismissed:    true,
			MoshiError:   "err",
			SessionID:    "ses",
			SessionTitle: "title",
			Workspace:    "ws",
			PaneID:       "p",
		},
		Args:         []string{"pr", "merge"},
		Title:        "t",
		Body:         "b",
		BodyFile:     true,
		ApprovalText: "a",
		GH:           "gh",
		Repo:         "o/r",
		PRTitle:      "pt",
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
		"approval_text",
		"args",
		"body",
		"body_file",
		"created",
		"directory",
		"dismissed",
		"exit_code",
		"gh",
		"id",
		"moshi_error",
		"moshi_pid",
		"output",
		"pane_id",
		"pr_title",
		"repo",
		"runner_pid",
		"session_id",
		"session_title",
		"state",
		"title",
		"updated",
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

// Load returns a GitHub Record. Another tool's request read as one would have
// no gh arguments, and saving it back would replace that request.
func TestLoadRefusesOtherToolsRequest(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	if err := SaveEnvelope(buildDemoEnvelope("env1")); err != nil {
		t.Fatal(err)
	}

	_, err := Load("env1")

	if err == nil {
		t.Error("Load read a demo envelope as a GitHub record, want an error")
	}
}
