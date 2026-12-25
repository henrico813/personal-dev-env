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
	// The request or the Runner cannot run now, and the request stays approved.
	OutcomeRefused
)

// Runs an approved request with r, or reports what an earlier call left. The
// request lock is held throughout, so of several callers only the first runs it.
func RunApproved(id string, r Runner) (Outcome, RunResult, error) {
	path := buildEnvelopePath(id)
	_, statErr := os.Stat(path)
	// A GitHub request with no envelope is a pr-write record.
	isRecord := r.Tool() == GitHubTool && errors.Is(statErr, os.ErrNotExist)
	if isRecord {
		path = recordPath(id)
	}
	lockFile, err := lockPath(path)
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	defer lockFile.Close()
	s, err := loadSaved(id, isRecord)
	if err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	if s.Tool() != r.Tool() {
		return OutcomeFailed, RunResult{}, fmt.Errorf("request %s is for %s, not %s", id, s.Tool(), r.Tool())
	}
	shared := s.SharedFields()
	switch shared.State {
	case StateApproved:
		return runLocked(s, r)
	case StateRan:
		return OutcomeRanEarlier, RunResult{Exit: shared.Exit, Output: shared.Output}, nil
	case StateDeclined:
		return OutcomeDeclined, RunResult{}, nil
	case StateRunning, StateInterrupted:
		return OutcomeInterrupted, RunResult{}, nil
	}
	return OutcomeWaiting, RunResult{}, nil
}

func loadSaved(id string, isRecord bool) (Saved, error) {
	if isRecord {
		rec, err := Load(id)
		return &rec, err
	}
	env, found, err := LoadEnvelope(id)
	if err != nil {
		return nil, err
	}
	if !found {
		return nil, fmt.Errorf("request %s: %w", id, os.ErrNotExist)
	}
	return env, nil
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

// The caller holds the request lock. The request is saved as running before
// the run, so a crash during it leaves a request that is never run again.
func runLocked(s Saved, r Runner) (Outcome, RunResult, error) {
	in, err := s.BuildRunInput()
	if err != nil {
		return OutcomeRefused, RunResult{}, err
	}
	if checker, ok := r.(readyChecker); ok {
		if err := checker.CheckReady(in); err != nil {
			return OutcomeRefused, RunResult{}, err
		}
	}
	shared := s.SharedFields()
	shared.State = StateRunning
	if err := s.SaveChange(); err != nil {
		return OutcomeFailed, RunResult{}, err
	}
	logRun(shared.ID, r.Tool())
	result, runErr := r.Run(context.Background(), in)
	outcome := OutcomeRan
	shared.State = StateRan
	// A failed run is saved as ran only when the Runner marks it Unchanged, so
	// --retry may ask again.
	runFailed := runErr != nil
	exitedNonzero := result.Exit != 0
	if runFailed || (exitedNonzero && !result.Unchanged) {
		outcome, shared.State = OutcomeInterrupted, StateInterrupted
	}
	s.SetResult(result)
	return outcome, result, errors.Join(runErr, s.SaveChange())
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
