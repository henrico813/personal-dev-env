// Package ghtool is pde-gh, which refuses pull request writes as gh, asks for
// approval as pde-gh-write and is the adapter program a registry file names
// for "github"; read Main, guardGH, requestWrite and serveAdapter first.
//
// It imports no pdev package but approval, and starts pde-pr-approve beside
// itself for Herdr, the phone and the runner.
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
	if picksAdapterMode(args) {
		return serveAdapter(args[2:], os.Stdin, os.Stdout)
	}
	return requestWrite(args[1:])
}

// Reports whether the first argument picks the adapter mode, which pdev
// starts for a request of the tool this program is registered for.
func picksAdapterMode(args []string) bool {
	return len(args) > 1 && args[1] == adapterMode
}

var (
	stdout io.Writer = os.Stdout
	stderr io.Writer = os.Stderr
)

func printError(err error) int {
	fmt.Fprintf(stderr, "pde-gh-write: %v\n", err)
	return exitFailed
}

// pde-pr-approve sends the phone question, talks to Herdr and runs a request
// approved late. Tests replace this so they never start it.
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

// Starts pde-pr-approve as the detached runner of a new request. Tests replace
// runnerStart so they start none.
var runnerStart = startApproveRunner

// Callers hold the request lock, because the runner PID is saved into rec.
func startApproveRunner(rec *approval.Record) {
	if path := findApproveProgram(); path != "" {
		approval.StartRunner(rec, path)
	}
}
