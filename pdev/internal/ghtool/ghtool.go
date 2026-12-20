// Package ghtool is pde-gh, which refuses pull request writes as gh and asks
// for approval as pde-gh-write; read Main, guardGH and requestWrite first.
//
// It imports no pdev package but approval, and starts pde-pr-approve beside
// itself for Herdr and the phone.
package ghtool

import (
	"fmt"
	"io"
	"os"
	"path/filepath"

	"pdev/internal/approval"
)

// gh's own exit codes pass through and can also be 1, 2, or 4. Only this
// program's stderr lines start with "pde-gh-write:", which tells the two apart.
const (
	exitFailed      = 1
	exitRejected    = 2
	exitWaiting     = 3
	exitDeclined    = 4
	exitInterrupted = 6
)

// Main runs the mode that args picks and returns the exit code. args includes
// the program name, as os.Args does, because gh and pde-gh-guard are picked
// by name.
func Main(args []string) int {
	switch filepath.Base(args[0]) {
	case "gh", "pde-gh-guard":
		return guardGH(args[1:])
	}
	// Hidden mode for the detached runner that runnerStart starts.
	if len(args) > 1 && args[1] == approval.RunnerFlag {
		if len(args) != 3 {
			return exitFailed
		}
		return runnerMain(args[2])
	}
	return requestWrite(args[1:])
}

var (
	stdout io.Writer = os.Stdout
	stderr io.Writer = os.Stderr
)

func printError(err error) int {
	fmt.Fprintf(stderr, "pde-gh-write: %v\n", err)
	return exitFailed
}

// pde-pr-approve sends the phone question and talks to Herdr. Tests replace
// this so they never start it.
var approveProgram = func() (string, error) { return approval.FindSibling("pde-pr-approve") }

// Returns the pde-pr-approve path, or "" when it cannot be found, which
// starts nothing.
func findApproveProgram() string {
	path, err := approveProgram()
	if err != nil {
		return ""
	}
	return path
}

// Starts pde-pr-approve --moshi-ask ID unless the saved phone question still
// runs. Callers hold the request lock.
func startMoshi(rec approval.Record) approval.Record {
	return approval.StartMoshi(rec, findApproveProgram())
}

// Starts pde-pr-approve --herdr-notify ID detached.
func startHerdrNotify(id string) {
	approval.StartHerdrNotify(id, findApproveProgram())
}
