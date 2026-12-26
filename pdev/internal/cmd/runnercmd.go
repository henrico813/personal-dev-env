package cmd

import (
	"fmt"
	"os"
	"time"

	"pdev/internal/approval"
)

// An answer restarts a lost runner as a copy of this program. Tests replace
// runnerStart so they never start the test binary.
var runnerStart = startOwnRunner

// Once a second is prompt enough for a person and cheap over a four-hour wait.
var runnerPoll = time.Second

// Callers hold the request lock, because the runner PID is saved into rec.
func startOwnRunner(rec *approval.Record) {
	self, err := os.Executable()
	if err != nil {
		return
	}
	approval.StartRunner(rec, self)
}

// Runs as pde-pr-approve --pde-runner ID, started detached with each request
// of any tool. It waits for the answer and runs the request with its tool's
// registered adapter, so an approval that comes after the agent stopped
// waiting still runs.
func runOnceAnswered(id string) int {
	self, _ := os.Executable()
	// An empty self starts nothing, so only the sidebar marker of an expired
	// request is left.
	if _, _, err := approval.RunOnceAnswered(id, runnerPoll, self); err != nil {
		fmt.Fprintf(stderr, "pde-pr-approve: %v\n", err)
		return exitFailed
	}
	return 0
}
