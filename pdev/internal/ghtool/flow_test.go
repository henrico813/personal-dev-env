package ghtool

import (
	"bytes"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

type flowEnv struct {
	gh, calls, gate string
	output          *bytes.Buffer
}

// The fake gh answers the lookups made before asking, then logs each call
// and runs tail.
func setupFlow(t *testing.T, tail string) flowEnv {
	t.Helper()
	dir := t.TempDir()
	env := flowEnv{gate: filepath.Join(dir, "gate"), output: &bytes.Buffer{}}
	env.gh, env.calls = approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"),
		approvaltest.GHAnswers("pr view", "title"), approvaltest.GHLogsCall, tail)
	t.Setenv("XDG_STATE_HOME", filepath.Join(dir, "state"))
	t.Setenv("PDE_GH_GATE", env.gate)
	approvaltest.Replace(t, &answerTimeout, 100*time.Millisecond)
	approvaltest.Replace[io.Writer](t, &stderr, env.output)
	return env
}

// newRequest runs pde-gh-write with args, as an agent does, and returns the
// request it leaves waiting. It fails unless that is the only one waiting.
func newRequest(t *testing.T, args []string) *approval.Record {
	t.Helper()
	// Nobody answers, so the wait is 0 for the rest of the test.
	approvaltest.Replace(t, &answerTimeout, 0)
	if code := requestWrite(args); code != exitWaiting {
		t.Fatalf("unanswered request returned %d, want %d", code, exitWaiting)
	}
	waiting := approval.Queued()
	if len(waiting) != 1 {
		t.Fatalf("%d requests waiting, want 1", len(waiting))
	}
	return waiting[0]
}

// requestAndAnswer makes a request, moves it to state, and returns its ID.
func requestAndAnswer(t *testing.T, args []string, state string) string {
	t.Helper()
	rec := newRequest(t, args)
	rec.State = state
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
	return rec.ID
}

func countCalls(t *testing.T, calls string) int {
	t.Helper()
	data, err := os.ReadFile(calls)
	if os.IsNotExist(err) {
		return 0
	}
	if err != nil {
		t.Fatal(err)
	}
	return strings.Count(string(data), "call")
}

// Agents rerun the identical command to learn the outcome; that must never post
// twice. Exit 1, the most common gh failure, must be reported, not retried.
// The bash version this replaces could not tell a write that already ran from
// one that was declined.
func TestRerunReportsResultWithoutRunningAgain(t *testing.T) {
	// The fake gh logs each call to env.calls, then exits 1.
	env := setupFlow(t, "exit 1")
	args := []string{"pr", "create", "--title", "T"}
	// Create the pending record, then approve it as pde-pr-approve would.
	id := requestAndAnswer(t, args, approval.StateApproved)

	// The first run starts gh; the second must only report the saved exit.
	first, second := requestWrite(args), requestWrite(args)

	if first != 1 || second != 1 {
		t.Errorf("runs returned %d and %d, want 1", first, second)
	}
	if calls := countCalls(t, env.calls); calls != 1 {
		t.Errorf("gh ran %d times, want 1", calls)
	}
	want := fmt.Sprintf("pde-gh-write: already ran %s, exit 1\n", id)
	if !strings.Contains(env.output.String(), want) {
		t.Errorf("output is missing %q:\n%s", want, env.output)
	}
}

// A declined request must stay declined, and rerunning a run that died midway
// could post twice.
func TestDecidedRequestsNeverRunGH(t *testing.T) {
	cases := []struct {
		state string
		code  int
		line  string
	}{
		{state: approval.StateDeclined, code: exitDeclined, line: "pde-gh-write: declined "},
		{state: approval.StateRunning, code: exitInterrupted, line: "pde-gh-write: interrupted "},
	}
	for _, tc := range cases {
		t.Run(tc.state, func(t *testing.T) {
			env := setupFlow(t, "")
			args := []string{"pr", "ready", "12"}
			// Put the record straight into the case's state, as an answer or a
			// killed run would leave it.
			id := requestAndAnswer(t, args, tc.state)

			code := requestWrite(args)

			if code != tc.code || !strings.Contains(env.output.String(), tc.line+id) {
				t.Errorf("run returned %d with output %q, want %d and %q", code, env.output, tc.code, tc.line)
			}
			if calls := countCalls(t, env.calls); calls != 0 {
				t.Errorf("gh ran %d times, want 0", calls)
			}
		})
	}
}

// gh must post the text the approver read. The body file is read when the
// request is made; if gh read the file when it ran, an agent could rewrite
// it after approval and post text nobody approved.
func TestPostsApprovedTextAfterFileChanges(t *testing.T) {
	// The fake gh saves the body it reads from standard input.
	env := setupFlow(t, approvaltest.GHSavesBody)
	body := filepath.Join(t.TempDir(), "body.md")
	if err := os.WriteFile(body, []byte("approved text"), 0o600); err != nil {
		t.Fatal(err)
	}
	id := requestAndAnswer(t, []string{"pr", "comment", "12", "--body-file", body}, approval.StateApproved)
	if err := os.WriteFile(body, []byte("rewritten text"), 0o600); err != nil {
		t.Fatal(err)
	}

	// A rerun would read the rewritten file and file a new request, so the
	// approved one is run by its ID, as the runner does.
	code := reportOrRunOutput(id, findGitHubAdapter(t), io.Discard)

	posted, err := os.ReadFile(env.calls + ".body")
	if code != 0 || err != nil || string(posted) != "approved text" {
		t.Fatalf("run returned %d and gh read %q (%v), want the approved text", code, posted, err)
	}
}

// An approval lasts four hours from its last change. After that the same
// command must ask again, so a stale yes cannot post hours or days later.
func TestExpiredApprovalNeedsNewAnswer(t *testing.T) {
	env := setupFlow(t, "")
	args := []string{"pr", "ready", "12"}
	// Approve the request five hours ago.
	rec := newRequest(t, args)
	rec.State = approval.StateApproved
	rec.Updated = time.Now().Add(-5 * time.Hour)
	if err := approval.Write(rec); err != nil {
		t.Fatal(err)
	}

	code := requestWrite(args)

	if code != exitWaiting || countCalls(t, env.calls) != 0 {
		t.Fatalf("rerun returned %d after %d gh calls, want %d and none", code, countCalls(t, env.calls), exitWaiting)
	}
}

// A merge refused by GitHub could not be asked again, because each rerun read
// the saved refusal. A retry must ask again after a failure, but never repost
// a write that worked.
func TestRetryAsksAgainOnlyAfterFailure(t *testing.T) {
	cases := []struct {
		name    string
		tail    string
		code    int
		waiting int
	}{
		{name: "failed", tail: "exit 1", code: exitWaiting, waiting: 1},
		{name: "succeeded", tail: "", code: 0, waiting: 0},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			env := setupFlow(t, tc.tail)
			args := []string{"pr", "ready", "12"}
			requestAndAnswer(t, args, approval.StateApproved)
			requestWrite(args)

			code := requestWrite(append([]string{retryOption}, args...))

			if code != tc.code || len(approval.Queued()) != tc.waiting {
				t.Errorf("retry returned %d with %d waiting, want %d and %d", code, len(approval.Queued()), tc.code, tc.waiting)
			}
			if calls := countCalls(t, env.calls); calls != 1 {
				t.Errorf("gh ran %d times, want 1", calls)
			}
		})
	}
}

// An agent whose write failed reruns the command and sees only the old
// failure. The rerun must say how to ask again.
func TestFailedRunRerunNamesRetryOption(t *testing.T) {
	env := setupFlow(t, "exit 1")
	args := []string{"pr", "ready", "12"}
	requestAndAnswer(t, args, approval.StateApproved)
	requestWrite(args)

	requestWrite(args)

	if !strings.Contains(env.output.String(), "with "+retryOption+" before pr") {
		t.Errorf("rerun output does not name %s:\n%s", retryOption, env.output)
	}
}

// An Esc meant for the agent once dismissed a request, and the agent's rerun
// left it unseen for half an hour. A rerun must put it back in the popup
// queue, have pde-pr-approve open the popup again, and tell the agent.
func TestRerunShowsDismissedRequestAgain(t *testing.T) {
	env := setupFlow(t, "")
	args := []string{"pr", "ready", "12"}
	rec := newRequest(t, args)
	rec.Dismissed = true
	if err := approval.SaveKeepingAge(rec); err != nil {
		t.Fatal(err)
	}
	// The fake pde-pr-approve logs how it was started.
	log := installFakeApproveProgram(t)

	code := requestWrite(args)

	if code != exitWaiting {
		t.Errorf("rerun returned %d, want %d", code, exitWaiting)
	}
	if queued := approval.Queued(); len(queued) != 1 {
		t.Errorf("%d requests in the popup queue, want 1", len(queued))
	}
	want := fmt.Sprintf("pde-gh-write: %s had been dismissed in the Herdr popup; it is back in the popup queue\n", rec.ID)
	if !strings.Contains(env.output.String(), want) {
		t.Errorf("output is missing %q:\n%s", want, env.output)
	}
	waitForLine(t, log, "--herdr-notify "+rec.ID)
}

// gh's exit codes overlap this program's, so agents tell the two apart by the
// "pde-gh-write:" prefix. The line printed when the wait ends once lacked it.
func TestUnansweredRequestLinesHaveProgramPrefix(t *testing.T) {
	env := setupFlow(t, "")

	code := requestWrite([]string{"pr", "ready", "12"})

	if code != exitWaiting {
		t.Errorf("unanswered request returned %d, want %d", code, exitWaiting)
	}
	for _, line := range strings.Split(strings.TrimSpace(env.output.String()), "\n") {
		if !strings.HasPrefix(line, "pde-gh-write: ") {
			t.Errorf("line %q lacks the pde-gh-write: prefix", line)
		}
	}
}

// Two agents can submit the same approved request at once; only one may run gh.
func TestConcurrentRunsCallGHOnce(t *testing.T) {
	// The fake gh loops until the gate file exists, so the test decides when
	// the first run finishes.
	env := setupFlow(t, `while [ ! -f "$PDE_GH_GATE" ]; do /bin/sleep 0.01; done`)
	args := []string{"pr", "merge", "12", "--squash"}
	requestAndAnswer(t, args, approval.StateApproved)
	// bytes.Buffer is not safe for the concurrent writes these runs make.
	stderr = io.Discard
	start := make(chan struct{})
	var group sync.WaitGroup

	// Start ten runs of the same approved command at the same moment.
	for i := 0; i < 10; i++ {
		group.Add(1)
		go func() {
			defer group.Done()
			<-start
			requestWrite(args)
		}()
	}
	close(start)
	// Hold the first gh open so the other runs queue on the lock, then let it
	// finish and wait for every run to return.
	waitUntilGHStarts(t, env.calls)
	releaseGH(t, env.gate)
	group.Wait()

	if calls := countCalls(t, env.calls); calls != 1 {
		t.Errorf("gh ran %d times, want 1", calls)
	}
}

// aqua installs gh as a symlink to aqua-proxy, which picks the tool by the
// name it was started under. Running the symlink's target made every
// approved write fail once aqua's directory was on PATH.
func TestApprovedWriteRunsGHThroughSymlink(t *testing.T) {
	env := setupFlow(t, `[ "${0##*/}" = gh ] || exit 127`)
	proxy := filepath.Join(filepath.Dir(env.gh), "aqua-proxy")
	if err := os.Rename(env.gh, proxy); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(proxy, env.gh); err != nil {
		t.Fatal(err)
	}
	args := []string{"pr", "ready", "12"}
	requestAndAnswer(t, args, approval.StateApproved)

	code := requestWrite(args)

	if code != 0 {
		t.Errorf("approved write returned %d, want 0:\n%s", code, env.output)
	}
}

func waitUntilGHStarts(t *testing.T, calls string) {
	t.Helper()
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if countCalls(t, calls) > 0 {
			return
		}
		time.Sleep(10 * time.Millisecond)
	}
	t.Fatal("gh did not start")
}

func releaseGH(t *testing.T, gate string) {
	t.Helper()
	if err := os.WriteFile(gate, nil, 0o600); err != nil {
		t.Fatal(err)
	}
}

// The same command in another checkout must not reuse an approval, or gh
// would act on the first checkout's repository.
func TestOtherDirectoryNeedsNewApproval(t *testing.T) {
	env := setupFlow(t, "")
	args := []string{"pr", "ready", "12"}
	first, second := t.TempDir(), t.TempDir()
	// Approve and run the command in the first directory.
	chdir(t, first)
	requestAndAnswer(t, args, approval.StateApproved)
	if code := requestWrite(args); code != 0 {
		t.Fatalf("approved run returned %d", code)
	}

	// The same command from the second directory must wait for a new answer.
	chdir(t, second)
	code := requestWrite(args)

	if code != exitWaiting || countCalls(t, env.calls) != 1 {
		t.Fatalf("second directory returned %d after %d gh calls", code, countCalls(t, env.calls))
	}
}

// The repository lookup needs the network; a rerun where it fails must still
// find the request that already ran instead of asking to post again.
func TestRerunSurvivesFailedRepoLookup(t *testing.T) {
	env := setupFlow(t, "")
	args := []string{"pr", "create", "--title", "T"}
	id := requestAndAnswer(t, args, approval.StateApproved)
	if code := requestWrite(args); code != 0 {
		t.Fatalf("approved run returned %d", code)
	}
	// Replace the fake gh with one whose repository lookup fails.
	approvaltest.RewriteFakeGH(t, env.gh, approvaltest.GHFails("repo view"), approvaltest.GHLogsCall)

	code := requestWrite(args)

	if code != 0 || countCalls(t, env.calls) != 1 || !strings.Contains(env.output.String(), "already ran "+id) {
		t.Fatalf("rerun returned %d after %d gh calls: %q", code, countCalls(t, env.calls), env.output)
	}
}

// Pull request text is public once gh posts it, and the approver cannot see
// private terms they never listed. A body the checkout's ci/scan refuses
// must be refused before anyone is asked, with only the scan's place shown.
func TestRequestRefusesTextFailingCheckoutScan(t *testing.T) {
	env := setupFlow(t, "")
	repo := initScannedCheckout(t)
	chdir(t, repo)

	code := requestWrite([]string{"pr", "create", "--title", "Add a setting", "--body", "a hint of it"})

	if code != exitRejected || len(approval.Queued()) != 0 || countCalls(t, env.calls) != 0 {
		t.Fatalf("returned %d with %d waiting after %d gh calls, want refusal and none", code, len(approval.Queued()), countCalls(t, env.calls))
	}
	if out := env.output.String(); !strings.Contains(out, "private-term text:3") || strings.Contains(out, "hint") {
		t.Errorf("output = %q, want the scan's place and not the text", out)
	}
}

// Makes a git checkout whose ci/scan refuses any text with "hint" in it, and
// returns its folder.
func initScannedCheckout(t *testing.T) string {
	t.Helper()
	repo := t.TempDir()
	if out, err := exec.Command("git", "init", "-q", repo).CombinedOutput(); err != nil {
		t.Fatalf("git init: %v %s", err, out)
	}
	scan := "if grep -q hint; then echo 'private-term text:3'; exit 1; fi\n"
	if err := os.MkdirAll(filepath.Join(repo, "ci"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(repo, "ci", "scan"), []byte(scan), 0o755); err != nil {
		t.Fatal(err)
	}
	return repo
}

func chdir(t *testing.T, dir string) {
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

// Stands in for pde-pr-approve with a script that logs its arguments, one
// start per line, and returns the log's path.
func installFakeApproveProgram(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	// A start that outlived the test could write its line while dir is removed.
	waitForProgramsAtCleanup(t)
	log := filepath.Join(dir, "log")
	fake := approvaltest.WriteScript(t, dir, "pde-pr-approve", `echo "$*" >> '`+log+`'`)
	approvaltest.Replace(t, &approveProgram, func() string { return fake })
	return log
}

// Makes the test's cleanup wait for every program started after this call,
// detached ones too. Call it after t.TempDir, so the wait ends before the temp
// folders are removed.
func waitForProgramsAtCleanup(t *testing.T) {
	t.Helper()
	ends := make([]int, 2)
	// syscall.Pipe leaves its ends open in the programs the test starts, so
	// each one holds the write end until it exits.
	if err := syscall.Pipe(ends); err != nil {
		t.Fatal(err)
	}
	readEnd, writeEnd := ends[0], ends[1]
	syscall.CloseOnExec(readEnd)
	// Only a read end that does not block can take the deadline below.
	if err := syscall.SetNonblock(readEnd, true); err != nil {
		t.Fatal(err)
	}
	programsEnded := os.NewFile(uintptr(readEnd), "started programs")
	t.Cleanup(func() {
		defer programsEnded.Close()
		_ = syscall.Close(writeEnd)
		limit := 10 * time.Second
		if err := programsEnded.SetReadDeadline(time.Now().Add(limit)); err != nil {
			t.Error(err)
			return
		}
		// The read ends once no program holds the write end.
		if _, err := io.Copy(io.Discard, programsEnded); err != nil {
			t.Errorf("a program the test started still ran after %v: %v", limit, err)
		}
	})
}

// Waits until the log at path holds line, since the programs that write it
// run detached.
func waitForLine(t *testing.T, path, line string) {
	t.Helper()
	for deadline := time.Now().Add(5 * time.Second); time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		data, _ := os.ReadFile(path)
		if strings.Contains(string(data), line+"\n") {
			return
		}
	}
	data, _ := os.ReadFile(path)
	t.Fatalf("%s = %q, want the line %q", path, data, line)
}

// An agent told only "declined" cannot tell what to change before it asks
// again, so the rerun passes on what the user typed when declining.
func TestDeclinedRerunPrintsUserComment(t *testing.T) {
	env := setupFlow(t, "")
	args := []string{"pr", "ready", "12"}
	rec := newRequest(t, args)
	rec.State, rec.Comment = approval.StateDeclined, "wait for CI first"
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	code := requestWrite(args)

	want := "pde-gh-write: declined " + rec.ID + "\npde-gh-write: the user's comment: wait for CI first\n"
	if code != exitDeclined || !strings.Contains(env.output.String(), want) {
		t.Errorf("run returned %d with output %q, want %d and %q", code, env.output, exitDeclined, want)
	}
}
