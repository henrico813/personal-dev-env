package cmd

import (
	"bytes"
	"errors"
	"os"
	"os/exec"
	"strings"
	"time"

	"pdev/internal/approval"
)

// moshi-hook cannot take back a question it has sent, so one sent for a
// request later answered in the Herdr popup stays on the phone until it shows
// "timed out" four hours later. Most popup answers come within seconds, so a
// request from Herdr asks the phone only once it is phoneDelay old. Tests
// replace waitBeforePhone so they do not wait.
const phoneDelay = 30 * time.Second

var waitBeforePhone = time.Sleep

// Runs as pde-pr-approve --moshi-ask ID, which pde-gh or the request
// program starts, and waits up to four hours for the phone answer, after
// phoneDelay for a request from Herdr. It saves the answer only while the
// request is pending and never runs it, which the runner, the waiting program
// or a rerun does.
func moshiAsk(args []string) int {
	if len(args) != 1 {
		return 1
	}
	answer, failure := approval.ChoiceNone, ""
	s, err := approval.LoadSavedRequest(args[0])
	// Outside Herdr no popup shows, and a rerun of an older request needs no
	// wait, so both ask at once. An answer during the wait stops this program,
	// and the reload checks again before anything is sent.
	loaded := err == nil
	inHerdr := os.Getenv("HERDR_ENV") == "1"
	if loaded && inHerdr && isPending(s) {
		// The cap keeps a clock set back after the request from delaying the phone.
		waitBeforePhone(min(time.Until(s.SharedFields().Created.Add(phoneDelay)), phoneDelay))
		s, err = approval.LoadSavedRequest(args[0])
		loaded = err == nil
	}
	// The question comes from the saved request, so it shows what the popup shows.
	if loaded && isPending(s) {
		ask := exec.Command("moshi-hook", append(buildSourceArgs(s), "--timeout", "4h", moshiQuestion(s))...)
		// This program runs detached and nobody reads its output, so moshi-hook's
		// reason for failing is kept for the record.
		var hookErr bytes.Buffer
		ask.Stderr = &hookErr
		commandErr := ask.Run()
		// moshi-hook ask exits 0 for yes and 1 for no; any other result, such as
		// exit 4 when Moshi cannot be reached or a killed helper, is no answer.
		var exitErr *exec.ExitError
		if commandErr == nil {
			answer = approval.ChoiceYes
		} else if errors.As(commandErr, &exitErr) && exitErr.ExitCode() == 1 {
			answer = approval.ChoiceNo
		} else {
			failure = moshiFailure(commandErr, hookErr.String())
		}
	}
	lock, err := approval.Lock(args[0])
	if err != nil {
		return 1
	}
	defer lock.Close()
	s, err = approval.LoadSavedRequest(args[0])
	isMissing := err != nil
	if isMissing || approval.Expired(s) {
		return 0
	}
	shared := s.SharedFields()
	hasAnswer := answer != approval.ChoiceNone
	if hasAnswer && isPending(s) {
		if err := recordAnswer(s, answer); err != nil {
			return 1
		}
		return 0
	}
	// The system reuses PIDs, so a stale one could look like a running question
	// and be signaled by approval.StopGroup. The PID is removed whenever this
	// ends while the request is live, with the failure for the waiting program
	// to report.
	if shared.MoshiPID != os.Getpid() {
		return 0
	}
	shared.MoshiPID = 0
	shared.MoshiError = failure
	if err := approval.SaveKeepingAge(s); err != nil {
		return 1
	}
	return 0
}

// Starts the moshi-hook ask arguments with the source and label that name s.
// moshi-hook allows only lowercase letters, digits, dots, dashes and
// underscores in a source, so another tool sends its registry name there and
// its card's tool name as the label.
func buildSourceArgs(s approval.Saved) []string {
	hookArgs := []string{"ask", "--require-remote", "--source", "pde-gh-write"}
	if s.Tool() != approval.GitHubTool {
		hookArgs = []string{"ask", "--require-remote", "--source", s.Tool()}
		if s.BuildCard().Tool != "" {
			hookArgs = append(hookArgs, "--label", s.BuildCard().Tool)
		}
	}
	return hookArgs
}

// moshiFailure joins the exit status with the last line moshi-hook printed,
// which names the cause, as in "moshi-hook: can't ask on your phone: ...".
func moshiFailure(err error, output string) string {
	lines := strings.Split(strings.TrimSpace(output), "\n")
	if last := lines[len(lines)-1]; last != "" {
		return err.Error() + ": " + last
	}
	return err.Error()
}

// Uses the popup's context lines, so the phone and the popup name a request the same way.
func moshiQuestion(s approval.Saved) string {
	lines := approval.ContextLines(s.BuildCard(), *s.SharedFields())
	lines[0] = "Approve " + lines[0] + "?"
	return strings.Join(lines, "\n")
}
