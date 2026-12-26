package cmd

import (
	"io"
	"os"

	"pdev/internal/approval"
)

const (
	exitFailed   = 1
	exitRejected = 2
)

// Main runs the mode that args picks and returns the exit code. args
// includes the program name, as os.Args does.
func Main(args []string) int {
	if len(args) == 3 {
		switch args[1] {
		// pde-gh and the request program start these two detached, beside
		// themselves.
		case "--moshi-ask":
			return moshiAsk(args[2:])
		case "--herdr-notify":
			return notifyHerdr(args[2])
		}
	}
	// Herdr runs this in the popup and passes the request ID in
	// PDE_REQUEST_ID.
	if len(args) == 2 && args[1] == "--herdr-popup" {
		return approvePopup(os.Getenv("PDE_REQUEST_ID"))
	}
	if len(args) == 2 && args[1] == "--herdr-inbox" {
		return openInbox()
	}
	return approve(args[1:])
}

var stderr io.Writer = os.Stderr

// Starts the program that runs an approved request of rec's tool. TestMain
// replaces runnerStart, so most tests never start one.
var runnerStart = startRunner

// A test replaces findSibling to start a fake runner for each tool.
var findSibling = approval.FindSibling

func startRunner(rec *approval.Record) {
	name, err := approval.PickRunnerProgram(rec.Tool)
	if err != nil {
		return
	}
	path, err := findSibling(name)
	if err != nil {
		return
	}
	approval.StartRunner(rec, path)
}
