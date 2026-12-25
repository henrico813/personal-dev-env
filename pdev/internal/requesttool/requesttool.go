// Package requesttool is the request program, which asks the user before an
// agent changes a tool other than GitHub; read RunCommand and requestChange
// first. It imports only the approval package from pdev, and starts the
// pde-pr-approve installed beside it for the Herdr popup and the phone.
package requesttool

import (
	"errors"
	"fmt"
	"io"
	"os"
	"time"

	"pdev/internal/approval"
)

// pde-gh-write uses the same codes where they share a meaning.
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

// Returns an exit code from 0 to 6, given args as os.Args holds them. With
// --pde-runner ID, it runs as the detached runner of request ID.
func RunCommand(args []string) int {
	args = args[1:]
	if isRunnerCall(args) {
		return runAfterAnswer(args[1])
	}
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

func isRunnerCall(args []string) bool {
	if len(args) != 2 {
		return false
	}
	return args[0] == approval.RunnerFlag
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
	id := approval.BuildEnvelopeID(tool, action, request, requestDir)
	env, err := approval.LoadOrCreateEnvelope(adapter, action, requestDir, id, request, retry)
	var refusal *approval.Refusal
	if errors.As(err, &refusal) {
		fmt.Fprintf(stderr, "request: the request was refused: %v\n", err)
		return exitRefused
	}
	if err != nil {
		return printError(err)
	}
	if env.State == approval.StatePending {
		if err := startWaitingPrograms(id, file); err != nil {
			return printError(err)
		}
		return waitThenReport(id, adapter)
	}
	return reportOrRun(id, adapter, stdout)
}

func printError(err error) int {
	fmt.Fprintf(stderr, "request: %v\n", err)
	return exitFailed
}

// Starts the Herdr popup, phone question and runner that a pending request
// waits on, under the request lock. A dismissed request goes back in the popup queue.
func startWaitingPrograms(id, file string) error {
	lock, err := approval.Lock(id)
	if err != nil {
		return err
	}
	defer lock.Close()
	s, err := approval.LoadSavedRequest(id)
	if err != nil {
		return err
	}
	shared := s.SharedFields()
	if shared.State != approval.StatePending {
		return nil
	}
	switch {
	// No runner has started, so this is the first call or the runner failed to start.
	case shared.RunnerPID == 0:
		fmt.Fprintf(stderr, "request: waiting for the user to approve %s. The user can also run pde-pr-approve %s in a terminal. The change runs once approved. To read its result, rerun this exact command from this folder without editing %s.\n", id, id, file)
		// pde-pr-approve finds the agent's Herdr pane and opens the popup.
		if os.Getenv("HERDR_ENV") == "1" {
			approval.StartHerdrNotify(id, findApproveProgram())
		}
	case shared.Dismissed:
		shared.Dismissed = false
		// Like dismissing, this does not restart the four-hour expiry.
		if err := approval.SaveKeepingAge(s); err != nil {
			return err
		}
		fmt.Fprintf(stderr, "request: %s had been dismissed in the Herdr popup; it is back in the popup queue\n", id)
		approval.StartHerdrNotify(id, findApproveProgram())
	}
	// The user cannot answer a phone notice, so only phone policy ask gets a phone
	// question. Notice and none wait for a screen that shows the whole card.
	if s.BuildCard().Phone == approval.PhoneAsk {
		approval.StartMoshi(s, findApproveProgram())
	}
	approval.EnsureRunner(s, runnerStart)
	return nil
}

func waitThenReport(id string, r approval.Runner) int {
	deadline := time.Now().Add(answerTimeout)
	for time.Now().Before(deadline) {
		if isAnswered(id) {
			break
		}
		time.Sleep(50 * time.Millisecond)
	}
	return reportOrRun(id, r, stdout)
}

// A request that cannot be read counts as unanswered, so the wait goes on.
func isAnswered(id string) bool {
	s, err := approval.LoadSavedRequest(id)
	if err != nil {
		return false
	}
	return s.SharedFields().State != approval.StatePending
}

// Runs request id if it is approved, or reports its state, and returns the
// exit code. The adapter's output goes to output and messages go to stderr.
func reportOrRun(id string, r approval.Runner, output io.Writer) int {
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
		fmt.Fprint(output, result.Output)
		if result.Exit != 0 {
			return exitRunFailed
		}
		return 0
	case approval.OutcomeDeclined:
		fmt.Fprintf(stderr, "request: declined %s\n", id)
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
	if moshiError := readMoshiError(id); moshiError != "" {
		fmt.Fprintf(stderr, "request: the phone question failed (%s); ask the user to check moshi-hook with moshi-hook status and moshi-hook doctor\n", moshiError)
	}
	return exitWaiting
}

// Returns why the phone question of request id failed, or "" when it did not
// fail or the request cannot be read.
func readMoshiError(id string) string {
	s, err := approval.LoadSavedRequest(id)
	if err != nil {
		return ""
	}
	return s.SharedFields().MoshiError
}

// pde-pr-approve asks on the phone and talks to Herdr; tests replace this.
var approveProgram = func() (string, error) { return approval.FindSibling("pde-pr-approve") }

// Returns the pde-pr-approve path, or "" when it is missing, which starts nothing.
func findApproveProgram() string {
	path, err := approveProgram()
	if err != nil {
		return ""
	}
	return path
}

// Starts this binary detached as --pde-runner ID. Tests replace it so no runner starts.
var runnerStart = startDetachedRunner

// Once a second is prompt enough for a person and cheap over a four-hour wait.
var runnerPoll = time.Second

// Callers must hold the request lock, because StartRunner saves the runner PID into s.
func startDetachedRunner(s approval.Saved) {
	path, err := os.Executable()
	if err != nil {
		return
	}
	approval.StartRunner(s, path)
}

// Waits for an answer, then runs through the same locked path as the
// agent's command, so the adapter runs at most once whichever gets there first.
func runAfterAnswer(id string) int {
	answered, err := approval.WaitForAnswer(id, runnerPoll, findApproveProgram())
	if err != nil {
		return exitFailed
	}
	if !answered {
		return 0
	}
	s, err := approval.LoadSavedRequest(id)
	if err != nil {
		return exitFailed
	}
	adapter, err := approval.FindAdapter(s.Tool())
	if err != nil {
		return exitFailed
	}
	return reportOrRun(id, adapter, io.Discard)
}
