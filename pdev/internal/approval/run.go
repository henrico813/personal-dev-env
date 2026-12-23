package approval

import (
	"context"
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
	// Ran now. With an error the result was not saved, so the record stays
	// running and later calls report it interrupted.
	OutcomeRan
	// An earlier call ran it; the result holds what it saved.
	OutcomeRanEarlier
	OutcomeWaiting
	OutcomeDeclined
	// A run started and never saved its result. The tool may have changed,
	// so the request never runs again.
	OutcomeInterrupted
	// The Runner cannot run now, and the request stays approved.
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
	rec, err := Load(id)
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	switch rec.State {
	case StateApproved:
		return runLocked(rec, r)
	case StateRan:
		return OutcomeRanEarlier, RunResult{Exit: rec.Exit, Output: rec.Output}, nil
	case StateDeclined:
		return OutcomeDeclined, RunResult{}, nil
	case StateRunning:
		return OutcomeInterrupted, RunResult{}, nil
	}
	return OutcomeWaiting, RunResult{}, nil
}

// Waits for an answer to request id, checking every poll, and reports whether
// one came. On expiry it stops the phone question and has program, the
// pde-pr-approve path, clear the sidebar marker.
func WaitForAnswer(id string, poll time.Duration, program string) (bool, error) {
	for {
		rec, err := Load(id)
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

// The caller holds the request lock. The record is saved as running before
// the run, so a crash during it leaves a record that is never run again.
func runLocked(rec Record, r Runner) (Outcome, RunResult, error) {
	if checker, ok := r.(readyChecker); ok {
		if err := checker.CheckReady(); err != nil {
			return OutcomeRefused, RunResult{}, err
		}
	}
	in, err := rec.ToRunInput()
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	rec.State = StateRunning
	if err := Save(rec); err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	logRun(rec.ID, r.Tool())
	result, err := r.Run(context.Background(), in)
	if err != nil {
		return OutcomeInterrupted, result, err
	}
	rec.Exit, rec.Output = result.Exit, result.Output
	rec.State = StateRan
	return OutcomeRan, result, Save(rec)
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
