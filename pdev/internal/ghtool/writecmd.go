package ghtool

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"pdev/internal/approval"
)

// Agent commands are killed after about two minutes, so the wait must end first.
var answerTimeout = 90 * time.Second

// Placed before pr, this option asks for approval again when a request's gh
// run failed. It is left out of the request ID, so a rerun without it reads
// the new result.
const retryOption = "--retry"

func requestWrite(args []string) int {
	retry := len(args) > 0 && args[0] == retryOption
	if retry {
		args = args[1:]
	}
	if asksForHelp(args) {
		printHelp()
		return 0
	}
	req, err := Parse(args, os.Stdin)
	if err != nil {
		fmt.Fprintf(stderr, "pde-gh-write: %v\n", err)
		return exitRejected
	}
	if findRealGH() == "" {
		return printError(errors.New("cannot find the real gh executable"))
	}
	// The same command in another directory is a different request, so an
	// approval never carries over between checkouts.
	req.Directory, _ = os.Getwd()
	var refusal *approval.Refusal
	if err := scanPublicText(req); errors.As(err, &refusal) {
		fmt.Fprintf(stderr, "pde-gh-write: %v\n", err)
		return exitRejected
	}
	request, err := json.Marshal(req)
	if err != nil {
		return printError(err)
	}
	adapter, err := approval.FindAdapter(toolName)
	if err != nil {
		return printError(err)
	}
	rec, err := approval.LoadOrCreateRecord(adapter, req.Operation, req.Directory, request, retry)
	if errors.As(err, &refusal) {
		fmt.Fprintf(stderr, "pde-gh-write: %v\n", err)
		return exitRejected
	}
	if err != nil {
		return printError(err)
	}
	if rec.State == approval.StatePending {
		if err := startWaitingPrograms(rec.ID); err != nil {
			return printError(err)
		}
		return waitForAnswer(rec.ID, adapter)
	}
	return reportOrRun(rec.ID, adapter)
}

// A help option anywhere wins, even as another option's value, so asking for
// help never files a request.
func asksForHelp(args []string) bool {
	return slices.ContainsFunc(args, func(arg string) bool {
		return arg == "-h" || arg == "--help"
	})
}

func printHelp() {
	fmt.Fprintf(stdout, `usage: pde-gh-write [--retry] pr {%s} [gh arguments...]

Each command becomes an approval request for the user, and gh runs it once
approved. Rerun the exact command to read the result. --retry asks again
after a failed gh run. For gh's own options, run gh pr <command> --help.
`, strings.Join(ListWriteOperations(), "|"))
}

// Starts the Herdr popup, the phone question and the runner of a pending
// request, and tells the agent when the request is new or was dismissed.
func startWaitingPrograms(id string) error {
	start, err := approval.StartWaitingPrograms(id, findApproveProgram(), runnerStart)
	switch start {
	case approval.WaitingNew:
		fmt.Fprintf(stderr, "pde-gh-write: waiting for approval in the Herdr popup or on the phone, or run pde-pr-approve %s in a terminal; it runs once approved, so rerun this exact command to read the result\n", id)
	case approval.WaitingRequeued:
		fmt.Fprintf(stderr, "pde-gh-write: %s had been dismissed in the Herdr popup; it is back in the popup queue\n", id)
	}
	return err
}

// A checkout with a ci/scan script, such as a public repository's, gets its
// title and body scanned before anyone is asked to approve them. The scan
// prints only rule and place, so its output is safe to show.
func scanPublicText(req Request) error {
	if !req.HasTitle && !req.HasBody {
		return nil
	}
	top, err := exec.Command("git", "-C", req.Directory, "rev-parse", "--show-toplevel").Output()
	if err != nil {
		return nil
	}
	root := strings.TrimSpace(string(top))
	script := filepath.Join(root, "ci", "scan")
	if _, err := os.Stat(script); err != nil {
		return nil
	}
	scan := exec.Command("bash", script, "text", "/dev/stdin")
	scan.Dir = root
	scan.Stdin = strings.NewReader(req.Title + "\n\n" + req.Body + "\n")
	var output bytes.Buffer
	scan.Stdout = &output
	err = scan.Run()
	var exit *exec.ExitError
	switch {
	case err == nil:
		return nil
	case errors.As(err, &exit) && exit.ExitCode() == 1:
		return &approval.Refusal{Reason: fmt.Sprintf("ci/scan found private text; line 1 is the title:\n%sreplace it and ask again", output.String())}
	default:
		return &approval.Refusal{Reason: fmt.Sprintf("ci/scan could not check the text (%v); run it by hand", err)}
	}
}

func waitForAnswer(id string, adapter approval.Runner) int {
	deadline := time.Now().Add(answerTimeout)
	for time.Now().Before(deadline) {
		if isAnswered(id) {
			break
		}
		time.Sleep(50 * time.Millisecond)
	}
	return reportOrRun(id, adapter)
}

// A request that cannot be read counts as unanswered, so the wait goes on.
func isAnswered(id string) bool {
	rec, err := approval.LoadRecord(id)
	if err != nil {
		return false
	}
	return rec.State != approval.StatePending
}

func reportOrRun(id string, adapter approval.Runner) int {
	return reportOrRunOutput(id, adapter, os.Stdout)
}

// Runs an approved request through approval.RunApproved, prints the result to
// output and returns gh's exit code.
func reportOrRunOutput(id string, adapter approval.Runner, output io.Writer) int {
	outcome, result, err := approval.RunApproved(id, adapter)
	switch outcome {
	case approval.OutcomeFailed:
		return printError(err)
	case approval.OutcomeRefused:
		// The request stays approved, so a rerun runs it once the registry
		// names its adapter again.
		fmt.Fprintf(stderr, "pde-gh-write: cannot run approved %s (%v); rerun this exact command\n", id, err)
		return exitFailed
	case approval.OutcomeRan:
		if err != nil {
			// The record stays running, so reruns report interrupted and never rerun.
			fmt.Fprintf(stderr, "pde-gh-write: gh exited %d but the result was not saved: %v\n", result.Exit, err)
		}
		fmt.Fprint(output, result.Output)
		return result.Exit
	case approval.OutcomeRanEarlier:
		fmt.Fprintf(stderr, "pde-gh-write: already ran %s, exit %d\n", id, result.Exit)
		if result.Exit != 0 {
			fmt.Fprintf(stderr, "pde-gh-write: to ask for approval again, rerun this exact command with %s before pr\n", retryOption)
		}
		fmt.Fprint(output, result.Output)
		return result.Exit
	case approval.OutcomeDeclined:
		fmt.Fprintf(stderr, "pde-gh-write: declined %s\n", id)
		return exitDeclined
	case approval.OutcomeInterrupted:
		fmt.Fprintf(stderr, "pde-gh-write: interrupted %s\n", id)
		if err != nil {
			fmt.Fprintf(stderr, "pde-gh-write: the run failed: %v\n", err)
		}
		return exitInterrupted
	}
	fmt.Fprintf(stderr, "pde-gh-write: still waiting for approval of %s; it runs once approved, so rerun this exact command later to read the result\n", id)
	// The phone question runs detached, so this is where its failure is seen.
	if moshiError := readMoshiError(id); moshiError != "" {
		fmt.Fprintf(stderr, "pde-gh-write: the phone question failed (%s); ask the user to check moshi-hook with moshi-hook status and moshi-hook doctor\n", moshiError)
	}
	return exitWaiting
}

// Returns why the phone question of request id failed, or "" when it did not
// fail or the request cannot be read.
func readMoshiError(id string) string {
	rec, err := approval.LoadRecord(id)
	if err != nil {
		return ""
	}
	return rec.MoshiError
}
