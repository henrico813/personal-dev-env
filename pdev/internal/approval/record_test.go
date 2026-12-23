package approval

import (
	"encoding/json"
	"slices"
	"testing"
	"time"
)

// The hub requests command and pde-sweep read these keys from a saved request,
// Shared's at the top level and the rest in a GitHub request's payload. A
// renamed key also drops that field from requests an older build saved.
func TestRecordKeepsJSONKeys(t *testing.T) {
	rec := Record{
		Shared: Shared{ID: "id", Directory: "dir", Created: time.Now(), Updated: time.Now(),
			State: StatePending, Exit: 1, Output: "out", MoshiPID: 1, RunnerPID: 1, Dismissed: true,
			MoshiError: "err", SessionID: "ses", SessionTitle: "title", Workspace: "ws", PaneID: "p"},
		Args: []string{"pr", "merge"}, Title: "t", Body: "b", BodyFile: true, ApprovalText: "a",
		GH: "gh", Repo: "o/r", PRTitle: "pt",
	}

	data, err := json.Marshal(rec)
	if err != nil {
		t.Fatal(err)
	}
	var keys map[string]json.RawMessage
	if err := json.Unmarshal(data, &keys); err != nil {
		t.Fatal(err)
	}

	want := []string{"approval_text", "args", "body", "body_file", "created", "directory", "dismissed",
		"exit_code", "gh", "id", "moshi_error", "moshi_pid", "output", "pane_id", "pr_title", "repo",
		"runner_pid", "session_id", "session_title", "state", "title", "updated", "workspace"}
	var got []string
	for key := range keys {
		got = append(got, key)
	}
	slices.Sort(got)
	if !slices.Equal(got, want) {
		t.Errorf("record keys = %v, want %v", got, want)
	}
}
