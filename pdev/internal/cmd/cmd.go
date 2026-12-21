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
		// pde-gh starts these two detached, beside itself.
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

// Starts the program that s.RunnerName names. TestMain replaces runnerStart,
// so most tests never start one.
var runnerStart = startRunner

// A test replaces findSibling to start a fake runner of each kind.
var findSibling = approval.FindSibling

func startRunner(s approval.Saved) {
	path, err := findSibling(s.RunnerName())
	if err != nil {
		return
	}
	approval.StartRunner(s, path)
}
