package requesttool

import (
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
	approveProgram = func() string { return "" }
	os.Unsetenv("HERDR_ENV")
	os.Exit(m.Run())
}

// Returns an adapter script whose run call runs runReply. Its prepare call
// returns the request as the payload and a card with the given phone policy.
func buildDemoAdapter(phone, runReply string) string {
	return `in=$(cat)
case $1 in
prepare)
	echo "{\"protocol\": 1, \"payload\": $in, \"card\": {\"full\": \"add a comment\", \"risk\": \"normal\", \"phone\": \"` + phone + `\"}}" ;;
run)
	` + runReply + ` ;;
esac`
}

// A run reply that adds the comment.
const addsComment = `echo '{"protocol": 1, "exit": 0, "output": "added app-31"}'`

// A run reply that fails and says the tool is unchanged.
const changesNothing = `echo '{"protocol": 1, "exit": 1, "output": "the tracker is read-only", "unchanged": true}'`

// Registers the demo adapter with script, gives the test its own state folder,
// and returns the adapter's call log and a request file.
func setUpDemoRequest(t *testing.T, script string) (log, file string) {
	t.Helper()
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	log = approvaltest.FakeAdapter(t, "demo", script)
	file = filepath.Join(t.TempDir(), "comment.json")
	if err := os.WriteFile(file, []byte(`{"comment": "first text"}`), 0o600); err != nil {
		t.Fatal(err)
	}
	approvaltest.Replace[io.Writer](t, &stderr, &strings.Builder{})
	return log, file
}

// Saves state as the user's answer to the one waiting request, under its
// lock, and reports whether a request was waiting.
func answerWaitingRequest(state string) bool {
	queue := approval.Queued()
	if len(queue) == 0 {
		return false
	}
	lock, err := approval.Lock(queue[0].ID)
	if err != nil {
		return false
	}
	defer lock.Close()
	rec, err := approval.LoadRecord(queue[0].ID)
	if err != nil {
		return false
	}
	rec.State = state
	return rec.SaveChange() == nil
}

// Has the user answer with state as soon as the agent's command has filed its
// request, so the answer comes during the command's wait.
func answerOnceFiled(t *testing.T, state string) {
	t.Helper()
	stop := make(chan struct{})
	done := make(chan struct{})
	go func() {
		defer close(done)
		for !answerWaitingRequest(state) {
			select {
			case <-stop:
				return
			case <-time.After(10 * time.Millisecond):
			}
		}
	}()
	t.Cleanup(func() {
		close(stop)
		<-done
	})
}

// Ends the wait at once, as if the user is away.
func skipAnswerWait(t *testing.T) {
	t.Helper()
	approvaltest.Replace(t, &answerTimeout, 0)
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

// Puts a fake pde-pr-approve in place that logs the arguments of each start,
// and returns the path of that log.
func installFakeApproveProgram(t *testing.T) (calls string) {
	t.Helper()
	program := approvaltest.WriteScript(t, t.TempDir(), "pde-pr-approve", `echo "$*" >> "$0.calls"`)
	approvaltest.Replace(t, &approveProgram, func() string { return program })
	return program + ".calls"
}

// Waits until the detached fake pde-pr-approve has logged a start with
// arguments want.
func waitForApproveStart(t *testing.T, calls, want string) {
	t.Helper()
	for deadline := time.Now().Add(5 * time.Second); time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		if strings.Contains(readLog(calls), want+"\n") {
			return
		}
	}
	t.Fatalf("pde-pr-approve starts %q, want one with %q", readLog(calls), want)
}

// A declined change must never reach the tool.
func TestRequestDeclinedExitsFourWithoutRun(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, addsComment))
	answerOnceFiled(t, approval.StateDeclined)

	code, _ := runRequestProgram(t, "demo", "comment", file)

	runLog := readLog(log)
	exitedFour := code == 4
	ranNothing := runLog == "prepare\n"
	if !exitedFour || !ranNothing {
		t.Errorf("request = %d with log %q, want 4 and no run", code, runLog)
	}
}

// The user may answer after the agent's 90-second wait. The request program
// must have started pde-pr-approve as the runner of its request, and the
// agent's rerun must read what that runner's step ran, without a second run.
func TestRequestRerunReadsLateYesResult(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneNone, addsComment))
	calls := installFakeApproveProgram(t)
	skipAnswerWait(t)

	// The agent's command files the request and stops waiting.
	if code, _ := runRequestProgram(t, "demo", "comment", file); code != 3 {
		t.Fatalf("first request = %d, want 3", code)
	}
	id := approval.Queued()[0].ID
	waitForApproveStart(t, calls, approval.RunnerFlag+" "+id)

	// The user says yes, and the runner does what pde-pr-approve does then.
	if !answerWaitingRequest(approval.StateApproved) {
		t.Fatal("no request was waiting for the late yes")
	}
	if _, _, err := approval.RunOnceAnswered(id, time.Millisecond, ""); err != nil {
		t.Fatal(err)
	}
	code, out := runRequestProgram(t, "demo", "comment", file)

	runLog := readLog(log)
	rerunSucceeded := code == 0
	printedResult := out == "added app-31"
	ranOnce := runLog == "prepare\nrun\n"
	if !rerunSucceeded || !printedResult || !ranOnce {
		t.Errorf("rerun = %d, %q with log %q, want 0, %q and one run", code, out, runLog, "added app-31")
	}
}

// The agent reads the tool's output to learn what the change made, such as
// the new issue's key. Each rerun must print the saved output without running
// again, since a second run would add the comment twice.
func TestRequestRerunPrintsResultWithoutRun(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, addsComment))
	answerOnceFiled(t, approval.StateApproved)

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
func TestRequestRerunRequeuesDismissedRequest(t *testing.T) {
	_, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneNone, addsComment))
	skipAnswerWait(t)
	runRequestProgram(t, "demo", "comment", file)
	dismissed := approval.Queued()[0]
	dismissed.Dismissed = true
	if err := approval.SaveKeepingAge(dismissed); err != nil {
		t.Fatal(err)
	}

	code, _ := runRequestProgram(t, "demo", "comment", file)

	queued := approval.Queued()
	stillWaiting := code == 3
	queuedOnce := len(queued) == 1
	if !stillWaiting || !queuedOnce {
		t.Errorf("rerun = %d with %d requests in the popup queue, want 3 and 1", code, len(queued))
	}
}

// After a run fails and changes nothing, each rerun exits 5 with the tool's
// output and neither asks nor runs again, so only --retry asks.
func TestRequestRerunExitsFiveAfterFailure(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, changesNothing))
	answerOnceFiled(t, approval.StateApproved)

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
func TestRetryOptionMakesNewRequest(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, changesNothing))
	answerOnceFiled(t, approval.StateApproved)
	runRequestProgram(t, "demo", "comment", file)
	skipAnswerWait(t)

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
func TestRetryOptionNeverRerunsInterruptedRun(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneAsk, "exit 1"))
	answerOnceFiled(t, approval.StateApproved)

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

// A failed prepare the test table shares, with the exit code request gives.
type failedPrepare struct {
	name   string
	script string
	want   int
}

// A refusal, which the agent fixes, and a bad reply, which the adapter's
// author fixes.
var failedPrepares = []failedPrepare{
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
}

// The user must never be asked to approve a request whose prepare failed, so
// none may be saved for the popup or the phone.
func TestRequestFailedPrepareSavesNothing(t *testing.T) {
	for _, tc := range failedPrepares {
		t.Run(tc.name, func(t *testing.T) {
			_, file := setUpDemoRequest(t, tc.script)

			runRequestProgram(t, "demo", "comment", file)

			saved, _ := filepath.Glob(filepath.Join(os.Getenv("XDG_STATE_HOME"), "pde", "approval", "*.json"))
			if len(saved) != 0 {
				t.Errorf("request saved %v, want nothing saved", saved)
			}
		})
	}
}

// The agent fixes a refusal and the adapter's author fixes a bad reply, so the
// two must exit with different codes, or the agent edits a request that was fine.
func TestRequestTellsRefusalFromBadReply(t *testing.T) {
	for _, tc := range failedPrepares {
		t.Run(tc.name, func(t *testing.T) {
			_, file := setUpDemoRequest(t, tc.script)

			code, _ := runRequestProgram(t, "demo", "comment", file)

			if code != tc.want {
				t.Errorf("request = %d, want %d", code, tc.want)
			}
		})
	}
}

// The runner and the tool's adapter read the action from the record, such as
// to pick a merge. The ACTION argument must be the one saved, or the user
// approves one action and the adapter is told another.
func TestRequestSavesActionArgument(t *testing.T) {
	_, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneNone, addsComment))
	skipAnswerWait(t)

	runRequestProgram(t, "demo", "comment", file)

	queued := approval.Queued()
	if len(queued) != 1 {
		t.Fatalf("%d requests waiting, want 1", len(queued))
	}
	if queued[0].Action != "comment" {
		t.Errorf("saved action = %q, want %q", queued[0].Action, "comment")
	}
}

// A tool may act on the folder it runs in, such as a checkout. The same
// command from another folder must be a new request, or a yes for one folder
// would change the other.
func TestRequestFromOtherFolderAsksAgain(t *testing.T) {
	_, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneNone, addsComment))
	skipAnswerWait(t)
	changeFolder(t, t.TempDir())
	runRequestProgram(t, "demo", "comment", file)
	if !answerWaitingRequest(approval.StateApproved) {
		t.Fatal("no request was waiting in the first folder")
	}
	changeFolder(t, t.TempDir())

	code, _ := runRequestProgram(t, "demo", "comment", file)

	if code != 3 {
		t.Errorf("request from another folder = %d, want 3, still waiting for its own answer", code)
	}
}

// Makes dir the working folder for the rest of the test.
func changeFolder(t *testing.T, dir string) {
	t.Helper()
	old, err := os.Getwd()
	if err != nil {
		t.Fatal(err)
	}
	if err := os.Chdir(dir); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.Chdir(old) })
}

// The user registers each program that may change a tool. A request for a
// tool with no registry file must file nothing and start no other tool's
// program, or one tool's adapter would get another tool's request.
func TestRequestForUnregisteredToolFilesNothing(t *testing.T) {
	log, file := setUpDemoRequest(t, buildDemoAdapter(approval.PhoneNone, addsComment))

	code, _ := runRequestProgram(t, "tracker", "comment", file)

	saved, _ := filepath.Glob(filepath.Join(os.Getenv("XDG_STATE_HOME"), "pde", "approval", "*.json"))
	failed := code == 1
	savedNothing := len(saved) == 0
	startedNothing := readLog(log) == ""
	if !failed || !savedNothing || !startedNothing {
		t.Errorf("request = %d, saved %v with adapter log %q, want 1, nothing saved and no start", code, saved, readLog(log))
	}
}
