package cmd

import (
	"fmt"

	"pdev/internal/approval"
)

// Saves choice on request id, with via, an approval.Answered value such as
// "popup key", and ends its phone question.
func saveAnswer(id, choice, via string) int {
	lockFile, err := approval.Lock(id)
	if err != nil {
		fmt.Fprintf(stderr, "pde-pr-approve: %v\n", err)
		return exitFailed
	}
	defer lockFile.Close()
	// Checked again under the lock, because another approver may have answered
	// or the request may have expired while the pager was open.
	rec, err := approval.LoadRecord(id)
	if err != nil || rec.State != approval.StatePending || approval.Expired(rec) {
		fmt.Fprintf(stderr, "pde-pr-approve: request %s was already handled or expired\n", id)
		return 0
	}
	ask := rec.MoshiPID
	if _, err := recordAnswer(rec, choice, via); err != nil {
		fmt.Fprintf(stderr, "pde-pr-approve: %v\n", err)
		return exitFailed
	}
	approval.StopGroup(ask)
	return 0
}

// Saves choice and via on a locked, loaded pending record, starts the runner
// on approval and clears the pane marker; it leaves the phone question
// running, since moshiAsk, which calls it, is that question.
func recordAnswer(rec *approval.Record, choice, via string) (*approval.Record, error) {
	rec.MoshiPID = 0
	rec.AnsweredVia = via
	rec.State = approval.StateDeclined
	if choice == approval.ChoiceYes {
		rec.State = approval.StateApproved
	}
	if err := rec.SaveChange(); err != nil {
		return rec, err
	}
	if rec.State == approval.StateApproved {
		approval.EnsureRunner(rec, runnerStart)
	}
	clearRecordMarker(rec)
	return rec, nil
}
