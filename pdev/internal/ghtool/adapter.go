package ghtool

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"

	"pdev/internal/approval"
)

// Runs approved gh pr commands with the gh at path gh. The foreground writer
// passes the gh it found on PATH, and the detached runner the gh saved with
// the request, since its PATH may lack gh.
type githubRunner struct{ gh string }

func (g githubRunner) Tool() string { return approval.GitHubTool }

// A gh that moved, such as on an upgrade, keeps the request approved, so a
// rerun that finds gh again can still run it. A payload that is not a record,
// or an Action other than its gh subcommand, is refused before a run is logged.
func (g githubRunner) CheckReady(in approval.RunInput) error {
	if g.gh == "" || !approval.IsExecutable(g.gh) {
		return errors.New("cannot find gh")
	}
	var rec approval.Record
	if err := json.Unmarshal(in.Payload, &rec); err != nil {
		return fmt.Errorf("saved request is not a pr-write record: %w", err)
	}
	want, err := rec.BuildRunInput()
	if err != nil {
		return err
	}
	if in.Action != want.Action {
		return fmt.Errorf("saved action %q is not the gh subcommand %q", in.Action, want.Action)
	}
	return nil
}

// Runs the approved command, or a merge with its stack steps. Every result is
// marked Unchanged, even though a failed gh may have changed GitHub, so
// --retry may still ask the user again after a failure.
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
	return approval.RunResult{Exit: exit, Output: capture.String(), Unchanged: true}, nil
}
