package ghtool

import (
	"context"
	"encoding/json"
	"errors"

	"pdev/internal/approval"
)

// Runs approved gh pr commands with the gh at path gh. The foreground writer
// passes the gh it found on PATH, and the detached runner the gh saved with
// the request, since its PATH may lack gh.
type githubRunner struct{ gh string }

func (g githubRunner) Tool() string { return approval.GitHubTool }

// A gh that moved, such as on an upgrade, keeps the request approved, so a
// rerun that finds gh again can still run it.
func (g githubRunner) CheckReady() error {
	if g.gh == "" || !approval.IsExecutable(g.gh) {
		return errors.New("cannot find gh")
	}
	return nil
}

// Runs the approved command, or a merge with its stack steps. A failed gh is
// a result, not an error, so --retry may ask again.
func (g githubRunner) Run(_ context.Context, in approval.RunInput) (approval.RunResult, error) {
	var rec approval.Record
	if err := json.Unmarshal(in.Payload, &rec); err != nil {
		return approval.RunResult{}, err
	}
	capture := &limitedBuffer{}
	var exit int
	if in.Action == "merge" {
		exit = runMerge(rec, g.gh, capture)
	} else {
		exit = runApproved(rec, g.gh, capture)
	}
	return approval.RunResult{Exit: exit, Output: capture.String()}, nil
}
