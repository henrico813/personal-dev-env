package approval

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"time"
)

// What RunApproved found or did. Each command maps it to its own exit codes and
// messages.
type Outcome int

const (
	// The request could not be locked, read or saved, and nothing ran.
	OutcomeFailed Outcome = iota
	// Ran now. With an error the result was not saved, so the request stays
	// running and later calls report it interrupted.
	OutcomeRan
	// An earlier call ran it; the result holds what it saved.
	OutcomeRanEarlier
	OutcomeWaiting
	OutcomeDeclined
	// A run started and never saved its result, or ended without pdev
	// knowing whether the tool changed. The request never runs again.
	OutcomeInterrupted
	// The payload or the registry no longer matches the request, so nothing
	// ran and the request stays approved.
	OutcomeRefused
)

// Runs an approved request with r, or reports what an earlier call left. The
// request lock is held throughout, so of several callers only the first runs it.
func RunApproved(id string, r Runner) (Outcome, RunResult, error) {
	lockFile, err := Lock(id)
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	defer lockFile.Close()
	rec, err := LoadRecord(id)
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	if rec.Tool != r.Tool() {
		return OutcomeFailed, RunResult{}, fmt.Errorf("request %s is for %s, not %s", id, rec.Tool, r.Tool())
	}
	switch rec.State {
	case StateApproved:
		return runLocked(rec, r)
	case StateRan:
		return OutcomeRanEarlier, RunResult{Exit: rec.Exit, Output: rec.Output}, nil
	case StateDeclined:
		return OutcomeDeclined, RunResult{}, nil
	case StateRunning, StateInterrupted:
		return OutcomeInterrupted, RunResult{}, nil
	}
	return OutcomeWaiting, RunResult{}, nil
}

// Waits for an answer to request id, then runs it with its tool's registered
// adapter, as the detached runner of every tool does. A request that expires
// unanswered gives OutcomeWaiting.
func RunOnceAnswered(id string, poll time.Duration, approveProgram string) (Outcome, RunResult, error) {
	answered, err := WaitForAnswer(id, poll, approveProgram)
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	if !answered {
		return OutcomeWaiting, RunResult{}, nil
	}
	return RunWithRegisteredAdapter(id)
}

// Runs request id as RunApproved does, with the adapter the registry names for
// the tool saved in its record.
func RunWithRegisteredAdapter(id string) (Outcome, RunResult, error) {
	rec, err := LoadRecord(id)
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	adapter, err := FindAdapter(rec.Tool)
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	return RunApproved(id, adapter)
}

// Waits for an answer to request id, checking every poll, and reports whether
// one came. On expiry it stops the phone question and has program, the
// pde-pr-approve path, clear the sidebar marker.
func WaitForAnswer(id string, poll time.Duration, program string) (bool, error) {
	for {
		rec, err := LoadRecord(id)
		if err != nil {
			return false, err
		}
		if Expired(rec) {
			StopGroup(rec.MoshiPID)
			if rec.PaneID != "" {
				StartHerdrNotify(rec.ID, program)
			}
			return false, nil
		}
		if rec.State != StatePending {
			return true, nil
		}
		time.Sleep(poll)
	}
}

// Waits up to limit for an answer to request id, as a program that files a
// request does before it reports to its agent. A request that cannot be read
// counts as unanswered, so the wait goes on.
func WaitBrieflyForAnswer(id string, limit time.Duration) {
	deadline := time.Now().Add(limit)
	for time.Now().Before(deadline) {
		rec, err := LoadRecord(id)
		wasRead := err == nil
		if wasRead && rec.State != StatePending {
			return
		}
		time.Sleep(50 * time.Millisecond)
	}
}

// Returns why the phone question of request id failed, or "" when it did not
// fail or the request cannot be read.
func ReadMoshiError(id string) string {
	rec, err := LoadRecord(id)
	if err != nil {
		return ""
	}
	return rec.MoshiError
}

// Returns what the user typed when declining request id, or "" when they
// typed nothing or the request cannot be read.
func ReadComment(id string) string {
	rec, err := LoadRecord(id)
	if err != nil {
		return ""
	}
	return rec.Comment
}

// The caller holds the request lock. The request is saved as running before
// the run, so a crash during it leaves a request that is never run again.
func runLocked(rec *Record, r Runner) (Outcome, RunResult, error) {
	in, err := rec.BuildRunInput()
	if err != nil {
		return OutcomeRefused, RunResult{}, err
	}
	rec.State = StateRunning
	if err := rec.SaveChange(); err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	logRun(rec.ID, r.Tool())
	result, runErr := r.Run(context.Background(), in)
	outcome := OutcomeRan
	rec.State = StateRan
	// A failed run is saved as ran only when the Runner marks it Unchanged, so
	// --retry may ask again.
	runFailed := runErr != nil
	exitedNonzero := result.Exit != 0
	if runFailed || (exitedNonzero && !result.Unchanged) {
		outcome, rec.State = OutcomeInterrupted, StateInterrupted
	}
	rec.setResult(result)
	return outcome, result, errors.Join(runErr, rec.SaveChange())
}

// Appends "ID TOOL TIME" to approval-runs.log beside the request folder, so
// a count can find a request that ran twice. A failed write is ignored,
// since the log must never stop an approved run.
func logRun(id, tool string) {
	path := filepath.Join(filepath.Dir(stateDir()), "approval-runs.log")
	file, err := os.OpenFile(path, os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o600)
	if err != nil {
		return
	}
	defer file.Close()
	fmt.Fprintf(file, "%s %s %s\n", id, tool, time.Now().UTC().Format(time.RFC3339))
}
