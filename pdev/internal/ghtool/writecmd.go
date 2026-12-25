package ghtool

import (
	"bytes"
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
	req, err := approval.Parse(args, os.Stdin)
	if err != nil {
		fmt.Fprintf(stderr, "pde-gh-write: %v\n", err)
		return exitRejected
	}
	gh := findRealGH()
	if gh == "" {
		return printError(errors.New("cannot find the real gh executable"))
	}
	req = scopeRequest(req)
	var refused refusedError
	if err := scanPublicText(req); errors.As(err, &refused) {
		fmt.Fprintf(stderr, "pde-gh-write: %v\n", err)
		return exitRejected
	}
	state, err := loadOrCreate(req, gh, retry)
	if errors.As(err, &refused) {
		fmt.Fprintf(stderr, "pde-gh-write: %v\n", err)
		return exitRejected
	}
	if err != nil {
		return printError(err)
	}
	if state == approval.StatePending {
		return waitForAnswer(req.ID, gh)
	}
	return reportOrRun(req.ID, gh)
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
`, strings.Join(approval.ListWriteOperations(), "|"))
}

// The lock stops two identical first requests from both creating a record;
// the later save could overwrite an approval or a finished run. A new request
// also starts the Herdr popup, the phone question, and the runner; a
// pending one restarts a phone question or runner that died, and opens the
// popup again if it was dismissed.
func loadOrCreate(req approval.Request, gh string, retry bool) (string, error) {
	lockFile, err := approval.Lock(req.ID)
	if err != nil {
		return "", err
	}
	defer lockFile.Close()
	rec, err := approval.Load(req.ID)
	// An expired record of any state is replaced, so after four hours the same
	// command needs a new approval and may run again.
	replace := err == nil && (approval.Expired(&rec) || retry && hasFailedRun(rec))
	if err == nil && !replace {
		if rec.State == approval.StatePending {
			// The owner asks the agent to send a dismissed request again, and a
			// rerun is all the agent can do. Saved here, because startMoshi and
			// approval.EnsureRunner save rec only when they restart something.
			if rec.Dismissed {
				rec.Dismissed = false
				// Like dismissing, this keeps the request's age.
				if err := approval.SaveKeepingAge(&rec); err != nil {
					return "", err
				}
				fmt.Fprintf(stderr, "pde-gh-write: %s had been dismissed in the Herdr popup; it is back in the popup queue\n", rec.ID)
				startHerdrNotify(rec.ID)
			}
			// Replace a phone question that ended without an answer, or the
			// request would wait with nothing to answer on the phone. startMoshi
			// does nothing while the earlier question is still running.
			startMoshi(&rec)
			approval.EnsureRunner(&rec, runnerStart)
		}
		return rec.State, nil
	}
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return "", err
	}
	if req.Repo == "" {
		// Looked up only after the ID is made, so a failed lookup on a rerun
		// still finds the same request.
		req.Repo = ghLookup(gh, req.Directory, "repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner")
	}
	if err := checkStackOrder(gh, req); err != nil {
		return "", err
	}
	text, fetchedTitle, err := approvalText(gh, req)
	if err != nil {
		return "", err
	}
	rec = approval.Record{
		Shared: approval.Shared{
			ID:        req.ID,
			State:     approval.StatePending,
			Created:   time.Now(),
			Directory: req.Directory,
			SessionID: os.Getenv("OPENCODE_SESSION_ID"),
		},
		Args:         req.Args,
		Title:        req.Title,
		Body:         req.Body,
		BodyFile:     req.BodyFile,
		ApprovalText: text,
		Repo:         req.Repo,
		GH:           gh,
		PRTitle:      currentTitle(gh, req, fetchedTitle),
	}
	if err := approval.Save(rec); err != nil {
		return "", err
	}
	fmt.Fprintf(stderr, "pde-gh-write: waiting for approval in the Herdr popup or on the phone, or run pde-pr-approve %s in a terminal; it runs once approved, so rerun this exact command to read the result\n", req.ID)
	// pde-pr-approve finds the agent's Herdr pane and opens the popup.
	if os.Getenv("HERDR_ENV") == "1" {
		startHerdrNotify(rec.ID)
	}
	// runnerStart saves rec, so it needs the ask PID that startMoshi saved.
	startMoshi(&rec)
	runnerStart(&rec)
	return approval.StatePending, nil
}

// Reports whether gh exited with a failure. A run cut off partway does not
// count, since gh may already have posted.
func hasFailedRun(rec approval.Record) bool {
	return rec.State == approval.StateRan && rec.Exit != 0
}

// The same command in another directory is a different request, so an
// approval never carries over between checkouts.
func scopeRequest(req approval.Request) approval.Request {
	req.Directory, _ = os.Getwd()
	req.ID = approval.RequestID(req)
	return req
}

// A checkout with a ci/scan script, such as a public repository's, gets its
// title and body scanned before anyone is asked to approve them. The scan
// prints only rule and place, so its output is safe to show.
func scanPublicText(req approval.Request) error {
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
		return refusedError{fmt.Sprintf("ci/scan found private text; line 1 is the title:\n%sreplace it and ask again", output.String())}
	default:
		return refusedError{fmt.Sprintf("ci/scan could not check the text (%v); run it by hand", err)}
	}
}

func waitForAnswer(id, gh string) int {
	deadline := time.Now().Add(answerTimeout)
	for time.Now().Before(deadline) {
		if rec, err := approval.Load(id); err == nil && rec.State != approval.StatePending {
			return reportOrRun(id, gh)
		}
		time.Sleep(50 * time.Millisecond)
	}
	return reportOrRun(id, gh)
}

func reportOrRun(id, gh string) int {
	return reportOrRunOutput(id, gh, os.Stdout)
}

// Runs an approved request through approval.RunApproved, prints the result to
// output and returns gh's exit code. The foreground writer passes the gh on
// its PATH, and the runner passes rec.GH, since its own PATH may lack gh.
func reportOrRunOutput(id, gh string, output io.Writer) int {
	outcome, result, err := approval.RunApproved(id, githubRunner{gh: gh})
	switch outcome {
	case approval.OutcomeFailed:
		return printError(err)
	case approval.OutcomeRefused:
		// A missing gh keeps the request approved, so a rerun runs it once gh is found.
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
	if rec, err := approval.Load(id); err == nil && rec.MoshiError != "" {
		fmt.Fprintf(stderr, "pde-gh-write: the phone question failed (%s); ask the user to check moshi-hook with moshi-hook status and moshi-hook doctor\n", rec.MoshiError)
	}
	return exitWaiting
}
