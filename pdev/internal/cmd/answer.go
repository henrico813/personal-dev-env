package cmd

import (
	"fmt"

	"pdev/internal/approval"
)

func saveAnswer(id, choice string) int {
	lockFile, err := approval.Lock(id)
	if err != nil {
		fmt.Fprintf(stderr, "pde-pr-approve: %v\n", err)
		return exitFailed
	}
	defer lockFile.Close()
	// Checked again under the lock, because another approver may have answered
	// or the request may have expired while the pager was open.
	s, err := approval.LoadSavedRequest(id)
	isMissing := err != nil
	if isMissing || !isAnswerable(s) {
		fmt.Fprintf(stderr, "pde-pr-approve: request %s was already handled or expired\n", id)
		return 0
	}
	ask := s.SharedFields().MoshiPID
	if err := recordAnswer(s, choice); err != nil {
		fmt.Fprintf(stderr, "pde-pr-approve: %v\n", err)
		return exitFailed
	}
	approval.StopGroup(ask)
	return 0
}

// Saves choice on a pending request the caller has locked and loaded, then
// starts the runner on approval and clears the pane marker. saveAnswer ends
// the phone question afterward; moshiAsk must not, because that question is
// the caller.
func recordAnswer(s approval.Saved, choice string) error {
	shared := s.SharedFields()
	shared.MoshiPID = 0
	shared.State = approval.StateDeclined
	if choice == approval.ChoiceYes {
		shared.State = approval.StateApproved
	}
	if err := s.SaveChange(); err != nil {
		return err
	}
	if shared.State == approval.StateApproved {
		approval.EnsureRunner(s, runnerStart)
	}
	clearPaneMarker(s)
	return nil
}

// Reports whether s still waits for an answer, expired or not.
func isPending(s approval.Saved) bool {
	return s.SharedFields().State == approval.StatePending
}

// Reports whether s can still be answered, since an expired request cannot.
func isAnswerable(s approval.Saved) bool {
	if approval.Expired(s) {
		return false
	}
	return isPending(s)
}
