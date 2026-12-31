// Package requesttool is the request program, which asks the user before an
// agent changes any registered tool; read RunCommand and requestChange first.
// It imports only the approval package from pdev, and starts the
// pde-pr-approve installed beside it for the Herdr popup, the phone question
// and the run of a request approved late.
package requesttool

import (
	"errors"
	"fmt"
	"io"
	"os"
	"time"

	"pdev/internal/approval"
)

// The exit codes an agent reads to learn what became of its request. Exit 0
// means the change ran.
const (
	exitFailed      = 1
	exitRefused     = 2
	exitWaiting     = 3
	exitDeclined    = 4
	exitRunFailed   = 5
	exitInterrupted = 6
)

// Placed before TOOL, it asks again when a run failed and changed nothing.
// It is left out of the request ID, so a rerun without it reads the new result.
const retryOption = "--retry"

// Returns an exit code from 0 to 6, given args as os.Args holds them.
func RunCommand(args []string) int {
	args = args[1:]
	retry := len(args) > 0 && args[0] == retryOption
	if retry {
		args = args[1:]
	}
	if len(args) != 3 {
		fmt.Fprintln(stderr, "usage: request [--retry] TOOL ACTION FILE")
		return exitRefused
	}
	return requestChange(args[0], args[1], args[2], retry)
}

var (
	stdout io.Writer = os.Stdout
	stderr io.Writer = os.Stderr
)

// Agent commands are killed after about two minutes, so the wait must end first.
// A killed command's run goes on in its own process group and loses its output,
// so reruns exit 6 until the request expires.
var answerTimeout = 90 * time.Second

// Reads file once, so a later edit changes nothing the user approves. A rerun
// with the same tool, action, file contents and working folder finds the request.
func requestChange(tool, action, file string, retry bool) int {
	request, err := os.ReadFile(file)
	if err != nil {
		fmt.Fprintf(stderr, "request: %v\n", err)
		return exitRefused
	}
	adapter, err := approval.FindAdapter(tool)
	if err != nil {
		return printError(err)
	}
	requestDir, err := os.Getwd()
	if err != nil {
		return printError(err)
	}
	rec, err := approval.LoadOrCreateRecord(adapter, action, requestDir, request, retry)
	var refusal *approval.Refusal
	if errors.As(err, &refusal) {
		fmt.Fprintf(stderr, "request: the request was refused: %v\n", err)
		return exitRefused
	}
	if err != nil {
		return printError(err)
	}
	if rec.State == approval.StatePending {
		if err := startWaitingPrograms(rec.ID, file); err != nil {
			return printError(err)
		}
		approval.WaitBrieflyForAnswer(rec.ID, answerTimeout)
	}
	return reportOrRun(rec.ID, adapter)
}

func printError(err error) int {
	fmt.Fprintf(stderr, "request: %v\n", err)
	return exitFailed
}

// Returns the path of pde-pr-approve, or "" to start nothing. Tests replace
// this so they never reach a real Herdr or phone.
var approveProgram = approval.FindApproveProgram

// Starts the Herdr popup, the phone question and the runner of a pending
// request, and tells the agent when the request is new or was dismissed.
func startWaitingPrograms(id, file string) error {
	program := approveProgram()
	// The runner is pde-pr-approve, so a yes that comes after this command
	// stopped waiting still runs the change.
	startRunner := func(rec *approval.Record) { approval.StartRunner(rec, program) }
	start, err := approval.StartWaitingPrograms(id, program, startRunner)
	switch start {
	case approval.WaitingNew:
		fmt.Fprintf(stderr, "request: waiting for the user to approve %s. The user can also run pde-pr-approve %s in a terminal. The change runs once approved. To read its result, rerun this exact command from this folder without editing %s.\n", id, id, file)
	case approval.WaitingRequeued:
		fmt.Fprintf(stderr, "request: %s had been dismissed in the Herdr popup; it is back in the popup queue\n", id)
	}
	return err
}

// Runs request id if it is approved, or reports its state, and returns the
// exit code. The adapter's output goes to stdout and messages go to stderr.
func reportOrRun(id string, r approval.Runner) int {
	outcome, result, err := approval.RunApproved(id, r)
	switch outcome {
	case approval.OutcomeFailed:
		return printError(err)
	case approval.OutcomeRefused:
		// The request stays approved, so a rerun runs it once the cause is fixed.
		fmt.Fprintf(stderr, "request: cannot run approved %s (%v); rerun this exact command from this folder\n", id, err)
		return exitFailed
	case approval.OutcomeRan, approval.OutcomeRanEarlier:
		if err != nil {
			// The request stays running, so reruns exit 6, even with --retry.
			fmt.Fprintf(stderr, "request: %s ran but its result was not saved (%v)\n", id, err)
		} else if result.Exit != 0 {
			// RunApproved saves a failed run as ran only when the adapter set unchanged.
			fmt.Fprintf(stderr, "request: the run of %s failed and changed nothing; to ask again, rerun this exact command from this folder with %s before TOOL\n", id, retryOption)
		}
		fmt.Fprint(stdout, result.Output)
		if result.Exit != 0 {
			return exitRunFailed
		}
		return 0
	case approval.OutcomeDeclined:
		fmt.Fprintf(stderr, "request: declined %s\n", id)
		if comment := approval.ReadComment(id); comment != "" {
			fmt.Fprintf(stderr, "request: the user's comment: %s\n", comment)
		}
		return exitDeclined
	case approval.OutcomeInterrupted:
		fmt.Fprintf(stderr, "request: the run of %s was cut off or failed, so the tool may have changed; check the tool by hand. Reruns exit 6 until the request expires four hours after the run; a rerun after that asks the user again.\n", id)
		if err != nil {
			fmt.Fprintf(stderr, "request: %v\n", err)
		}
		return exitInterrupted
	}
	fmt.Fprintf(stderr, "request: still waiting for approval of %s; it runs once approved, so rerun this exact command from this folder later to read the result\n", id)
	// The phone question runs detached, so this is where its failure is seen.
	if moshiError := approval.ReadMoshiError(id); moshiError != "" {
		fmt.Fprintf(stderr, "request: the phone question failed (%s); ask the user to check moshi-hook with moshi-hook status and moshi-hook doctor\n", moshiError)
	}
	return exitWaiting
}
