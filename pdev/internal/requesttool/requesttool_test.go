package requesttool

import (
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// Keeps go test from reaching your Herdr or phone, or starting a runner.
func TestMain(m *testing.M) {
	runnerStart = func(approval.Saved) {}
	approveProgram = func() (string, error) { return "", errors.New("tests set approveProgram") }
	os.Unsetenv("HERDR_ENV")
	os.Exit(m.Run())
}

// Returns an adapter script whose run call runs runReply. Its prepare call
// returns the request as the payload and a card with the given phone policy,
// and refuses once "$log.added" exists, as a tracker would.
func buildDemoAdapter(phone, runReply string) string {
	return `in=$(cat)
case $1 in
prepare)
	if [ -e "$log.added" ]; then echo '{"protocol": 1, "refused": "the comment is already added"}'; exit 0; fi
	echo "{\"protocol\": 1, \"payload\": $in, \"card\": {\"full\": \"add a comment\", \"risk\": \"normal\", \"phone\": \"` + phone + `\"}}" ;;
run)
	` + runReply + ` ;;
esac`
}

// A run reply that adds the comment.
const addsComment = `touch "$log.added"; echo '{"protocol": 1, "exit": 0, "output": "added app-31"}'`

// Registers the demo adapter with script, gives the test its own state folder,
// and returns the adapter's call log and a request file.
func setUpDemoRequest(t *testing.T, script string) (log, file string) {
	t.Helper()
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	log = approvaltest.FakeAdapter(t, "demo", script)
	file = filepath.Join(t.TempDir(), "comment.json")
	writeRequestFile(t, file, `{"comment": "first text"}`)
	approvaltest.Replace[io.Writer](t, &stderr, &strings.Builder{})
	return log, file
}

// Writes text as the agent's request file.
func writeRequestFile(t *testing.T, file, text string) {
	t.Helper()
	if err := os.WriteFile(file, []byte(text), 0o600); err != nil {
		t.Fatal(err)
	}
}

// Has the runner save state as the user's answer 100 ms into the agent's wait.
func answerAfterWaitStarts(t *testing.T, state string) {
	t.Helper()
	approvaltest.Replace(t, &runnerStart, func(s approval.Saved) {
		go func() {
			time.Sleep(100 * time.Millisecond)
			s.SharedFields().State = state
			_ = s.SaveChange()
		}()
	})
}

// Starts no runner and ends the wait at once, as if the user is away.
func leaveUnanswered(t *testing.T) {
	t.Helper()
	approvaltest.Replace(t, &runnerStart, func(approval.Saved) {})
	approvaltest.Replace(t, &answerTimeout, 0)
}

// Saves a yes to the one waiting request, as a late answer, and returns its ID.
func approveWaitingRequest(t *testing.T) string {
	t.Helper()
	queue := approval.ListQueue(false)
	queue[0].SharedFields().State = approval.StateApproved
	if err := queue[0].SaveChange(); err != nil {
		t.Fatal(err)
	}
	return queue[0].SharedFields().ID
}

// Runs the request program with args and returns its exit code and stdout.
func runRequestProgram(t *testing.T, args ...string) (int, string) {
	t.Helper()
	var out strings.Builder
	approvaltest.Replace[io.Writer](t, &stdout, &out)
	code := RunCommand(append([]string{"request"}, args...))
	return code, out.String()
}

// Returns the adapter's call log, such as "prepare\nrun\n", or "" before any call.
func readLog(log string) string {
	data, _ := os.ReadFile(log)
	return string(data)
}

// A declined change must never reach the tool.
func TestDeclinedRequestExitsFourWithoutRun(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, addsComment))
	answerAfterWaitStarts(t, approval.StateDeclined)

	code, _ := runRequestProgram(t, "demo", "comment", file)

	runLog := readLog(log)
	exitedFour := code == 4
	ranNothing := runLog == "prepare\n"
	if !exitedFour || !ranNothing {
		t.Errorf("request = %d with log %q, want 4 and no run", code, runLog)
	}
}

// The user may answer after the agent's 90-second wait. The detached runner
// must then run the change, and the agent's rerun must read its result.
func TestLateYesResultReachesAgentRerun(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, addsComment))
	leaveUnanswered(t)
	if code, _ := runRequestProgram(t, "demo", "comment", file); code != 3 {
		t.Fatalf("first request = %d, want 3", code)
	}
	id := approveWaitingRequest(t)

	runnerCode, _ := runRequestProgram(t, approval.RunnerFlag, id)
	runLog := readLog(log)
	code, out := runRequestProgram(t, "demo", "comment", file)

	runnerSucceeded := runnerCode == 0
	ranOnce := runLog == "prepare\nrun\n"
	if !runnerSucceeded || !ranOnce {
		t.Errorf("runner = %d with log %q, want 0 and one run", runnerCode, runLog)
	}
	rerunSucceeded := code == 0
	printedResult := out == "added app-31"
	if !rerunSucceeded || !printedResult {
		t.Errorf("rerun = %d, %q, want 0, %q", code, out, "added app-31")
	}
}

// The agent reads the tool's output to learn what the change made, such as
// the new issue's key. Each rerun must print the saved output without running
// again, since a second run would add the comment twice.
func TestRerunReadsResultWithoutRunningAgain(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, addsComment))
	answerAfterWaitStarts(t, approval.StateApproved)

	for i := 0; i < 3; i++ {
		code, out := runRequestProgram(t, "demo", "comment", file)
		succeeded := code == 0
		printedResult := out == "added app-31"
		if !succeeded || !printedResult {
			t.Errorf("call %d = %d, %q, want 0, %q", i+1, code, out, "added app-31")
		}
	}

	if got := readLog(log); got != "prepare\nrun\n" {
		t.Errorf("adapter log = %q, want one prepare and one run", got)
	}
}

// An Esc meant for the agent can dismiss a request in the Herdr popup. The
// agent's rerun must put it back in the popup queue, or the user never sees it.
func TestRerunShowsDismissedRequestAgain(t *testing.T) {
	_, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneNone, addsComment))
	leaveUnanswered(t)
	runRequestProgram(t, "demo", "comment", file)
	// A live runner PID keeps the rerun from treating the request as new.
	dismissed := approval.ListQueue(false)[0]
	dismissed.SharedFields().Dismissed = true
	dismissed.SharedFields().RunnerPID = os.Getpid()
	if err := approval.SaveKeepingAge(dismissed); err != nil {
		t.Fatal(err)
	}

	code, _ := runRequestProgram(t, "demo", "comment", file)

	queued := approval.ListQueue(false)
	stillWaiting := code == 3
	queuedOnce := len(queued) == 1
	if !stillWaiting || !queuedOnce {
		t.Errorf("rerun = %d with %d requests in the popup queue, want 3 and 1", code, len(queued))
	}
}

// After a run fails and changes nothing, each rerun of the request
// program exits 5 with the tool's output and neither asks nor runs again; only
// --retry asks.
func TestRerunAfterFailedRunExitsFive(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, `echo '{"protocol": 1, "exit": 1, "output": "the tracker is read-only", "unchanged": true}'`))
	answerAfterWaitStarts(t, approval.StateApproved)

	for i := 0; i < 2; i++ {
		code, out := runRequestProgram(t, "demo", "comment", file)
		exitedFive := code == 5
		printedToolOutput := out == "the tracker is read-only"
		if !exitedFive || !printedToolOutput {
			t.Errorf("call %d = %d, %q, want 5 and the tool's output", i+1, code, out)
		}
	}

	if got := readLog(log); got != "prepare\nrun\n" {
		t.Errorf("adapter log = %q, want one prepare and one run", got)
	}
}

// --retry must ask the user again after a run that changed nothing, and a
// plain rerun must then read the new request, not the old failure.
func TestRetryMakesNewRequest(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, `echo '{"protocol": 1, "exit": 1, "output": "the tracker is read-only", "unchanged": true}'`))
	answerAfterWaitStarts(t, approval.StateApproved)
	runRequestProgram(t, "demo", "comment", file)
	leaveUnanswered(t)

	retryCode, _ := runRequestProgram(t, "--retry", "demo", "comment", file)
	rerunCode, _ := runRequestProgram(t, "demo", "comment", file)

	retryWaits := retryCode == 3
	rerunWaits := rerunCode == 3
	if !retryWaits || !rerunWaits {
		t.Errorf("--retry = %d, rerun = %d, want 3 and 3", retryCode, rerunCode)
	}
	if got := readLog(log); got != "prepare\nrun\nprepare\n" {
		t.Errorf("adapter log = %q, want a second prepare", got)
	}
}

// A run that fails with no valid reply may have changed the tool, so --retry
// must exit 6 rather than ask again and risk a second change.
func TestRetryNeverRerunsInterruptedRun(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, "exit 1"))
	answerAfterWaitStarts(t, approval.StateApproved)

	firstCode, _ := runRequestProgram(t, "demo", "comment", file)
	retryCode, _ := runRequestProgram(t, "--retry", "demo", "comment", file)

	runLog := readLog(log)
	firstInterrupted := firstCode == 6
	retryInterrupted := retryCode == 6
	ranOnce := runLog == "prepare\nrun\n"
	if !firstInterrupted || !retryInterrupted || !ranOnce {
		t.Errorf("request = %d, --retry = %d with log %q, want 6, 6 and one prepare and one run", firstCode, retryCode, runLog)
	}
}

// The agent fixes a refusal and the adapter's author fixes a bad reply, so they
// get different exit codes. Neither saves a request for the popup or phone.
func TestFailedPrepareExitsWithoutSaving(t *testing.T) {
	for _, tc := range []struct {
		name   string
		script string
		want   int
	}{
		{
			name:   "refused",
			script: `echo '{"protocol": 1, "refused": "comment must not be empty"}'`,
			want:   2,
		},
		{
			name:   "reply not JSON",
			script: "echo done",
			want:   1,
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			_, file := setUpDemoRequest(t, tc.script)

			code, _ := runRequestProgram(t, "demo", "comment", file)

			saved, _ := filepath.Glob(filepath.Join(os.Getenv("XDG_STATE_HOME"), "pde", "approval", "*.json"))
			exitedAsWanted := code == tc.want
			savedNothing := len(saved) == 0
			if !exitedAsWanted || !savedNothing {
				t.Errorf("request = %d and saved %v, want %d and nothing saved", code, saved, tc.want)
			}
		})
	}
}

// A phone question for a notice or none card would let the user approve a
// change without seeing the whole card.
func TestPhoneQuestionOnlyForAskCards(t *testing.T) {
	wantAsked := map[string]bool{
		approval.PhoneAsk:    true,
		approval.PhoneNotice: false,
		approval.PhoneNone:   false,
	}
	for phone, want := range wantAsked {
		t.Run(phone, func(t *testing.T) {
			_, file := setUpDemoRequest(t, buildDemoAdapter(phone, addsComment))
			program := approvaltest.WriteScript(t, t.TempDir(), "pde-pr-approve", "exit 0")
			approvaltest.Replace(t, &approveProgram, func() (string, error) { return program, nil })
			leaveUnanswered(t)

			runRequestProgram(t, "demo", "comment", file)

			if asked := approval.ListQueue(false)[0].SharedFields().MoshiPID != 0; asked != want {
				t.Errorf("phone question started = %v, want %v", asked, want)
			}
		})
	}
}
