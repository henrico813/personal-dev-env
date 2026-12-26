package ghtool

import (
	"io"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// An approval can arrive after the agent's 90-second wait. The runner then
// runs gh once and saves its output, so the agent's rerun still prints the
// new PR's URL. A runner restarted by the popup or phone inherits their
// PATH, which may lack gh, so it runs the gh path saved with the request. It
// also runs gh in the request's directory, where gh finds the repository.
func TestRunnerSavesApprovedOutputForRerun(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The fake gh prints a PR URL and the directory it runs in, and logs
	// each call.
	workdir := t.TempDir()
	gh, calls := approvaltest.FakeGH(t, "echo https://github.com/owner/repo/pull/7", approvaltest.GHLogsCall, "pwd")
	// An empty PATH, so only the saved gh path can work.
	t.Setenv("PATH", t.TempDir())
	// Check the record every 10 milliseconds instead of every second, so the
	// test is quick.
	approvaltest.Replace(t, &runnerPoll, 10*time.Millisecond)
	rec := buildGitHubRecord(t, approval.Record{
		ID:        "runner",
		State:     approval.StatePending,
		Directory: workdir,
	}, approvedCommand{
		Args: []string{"pr", "create"},
		GH:   gh,
	})
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	// Start the runner on the pending request, then approve it.
	result := make(chan int, 1)
	go func() { result <- runnerMain(rec.ID) }()

	rec.State = approval.StateApproved
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	if code := approvaltest.Receive(t, result); code != 0 {
		t.Fatalf("runner returned %d", code)
	}
	// The rerun gets an unusable gh path, so its output can only be the saved one.
	var rerun strings.Builder
	code := reportOrRunOutput(rec.ID, githubAdapter{gh: "unused-gh"}, &rerun)
	succeeded := code == 0
	printsURL := strings.Contains(rerun.String(), "pull/7")
	printsWorkdir := strings.Contains(rerun.String(), workdir)
	if !succeeded || !printsURL || !printsWorkdir {
		t.Fatalf("rerun returned %d with %q", code, rerun.String())
	}
	if n := countCalls(t, calls); n != 1 {
		t.Fatalf("gh ran %d times", n)
	}
}

// The saved gh can move after the request is made, such as on an upgrade.
// Recording a failed run would lose the approved write; leaving it approved
// lets a rerun from the same directory do it.
func TestRunnerWithMissingGHKeepsApproval(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	discardStderr(t)
	rec := buildGitHubRecord(t, approval.Record{
		ID:    "moved",
		State: approval.StateApproved,
	}, approvedCommand{
		Args: []string{"pr", "create"},
		GH:   filepath.Join(t.TempDir(), "gh"),
	})
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	code := runnerMain(rec.ID)

	got, err := approval.LoadRecord(rec.ID)
	if err != nil {
		t.Fatal(err)
	}
	failed := code != 0
	stillApproved := got.State == approval.StateApproved
	if !failed || !stillApproved {
		t.Fatalf("runner returned %d, state %q; want a failure and still approved", code, got.State)
	}

	// A rerun that finds gh on PATH uses it, not the saved path that moved.
	gh, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)
	rerunCode := reportOrRunOutput(rec.ID, githubAdapter{gh: gh}, io.Discard)

	rerunSucceeded := rerunCode == 0
	ranOnce := countCalls(t, calls) == 1
	if !rerunSucceeded || !ranOnce {
		t.Fatalf("rerun with gh on PATH returned %d after %d gh calls; want 0 and 1", rerunCode, countCalls(t, calls))
	}
}

// A rerun of a pending request restarts a runner that died. Saving the new
// runner's PID must not restart the four-hour expiry, or an agent rerunning
// a request whose runner keeps dying would keep it pending forever.
func TestRunnerRestartKeepsRequestAge(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The fake runner just sleeps, standing in for one waiting for an answer.
	fake := approvaltest.WriteScript(t, t.TempDir(), "runner", "sleep 30")
	approvaltest.Replace(t, &runnerStart, startDetachedRunner)
	approvaltest.Replace(t, &runnerProgram, func() (string, error) { return fake, nil })
	// The saved runner PID belongs to a process that has already exited, and
	// the request was made three hours ago.
	saved := time.Now().Add(-3 * time.Hour).Round(0)
	rec := buildGitHubRecord(t, approval.Record{
		ID:        "dead",
		RunnerPID: deadPID(t),
		State:     approval.StatePending,
		Updated:   saved,
	}, approvedCommand{Args: []string{"pr", "comment", "12"}})
	if err := approval.Write(rec); err != nil {
		t.Fatal(err)
	}

	err := startWaitingPrograms(rec.ID)

	if err != nil {
		t.Fatalf("rerun err %v", err)
	}
	got, err := approval.LoadRecord(rec.ID)
	if err != nil {
		t.Fatal(err)
	}
	if got.State != approval.StatePending {
		t.Fatalf("rerun state %q", got.State)
	}
	// Kill the new runner's group at the end; it would otherwise sleep for 30 seconds.
	if got.RunnerPID != 0 {
		t.Cleanup(func() { _ = syscall.Kill(-got.RunnerPID, syscall.SIGKILL) })
	}
	replacedRunner := got.RunnerPID != rec.RunnerPID
	runnerRuns := approval.ProcessAlive(got.RunnerPID)
	if !replacedRunner || !runnerRuns {
		t.Fatalf("record %#v", got)
	}
	if !got.Updated.Equal(saved) {
		t.Errorf("rerun moved the last change from %v to %v", saved, got.Updated)
	}
}

// Reruns and answers check the saved PIDs of the runner and the phone
// question, and start a new one when a PID is missing or dead. Without a
// runner, a late approval waits for the agent to rerun the command; without
// the phone question's PID, a rerun sends a second question to the phone.
// The runner's save writes the whole record, so it must get the record that
// already holds the phone question's PID.
func TestRequestSavesRunnerAndPhonePIDs(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The fake runner and phone question just sleep, standing in for ones
	// waiting for an answer. The real startDetachedRunner starts the runner.
	dir := t.TempDir()
	runner := approvaltest.WriteScript(t, dir, "runner", "sleep 30")
	ask := approvaltest.WriteScript(t, dir, "ask", "sleep 30")
	approvaltest.Replace(t, &runnerStart, startDetachedRunner)
	approvaltest.Replace(t, &runnerProgram, func() (string, error) { return runner, nil })
	approvaltest.Replace(t, &approveProgram, func() (string, error) { return ask, nil })
	discardStderr(t)

	rec := buildGitHubRecord(t, approval.Record{
		ID:    "new",
		State: approval.StatePending,
	}, approvedCommand{Args: []string{"pr", "comment", "12"}})
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	err := startWaitingPrograms(rec.ID)

	if err != nil {
		t.Fatal(err)
	}
	got, err := approval.LoadRecord("new")
	if err != nil {
		t.Fatal(err)
	}
	// Kill both process groups at the end; they would otherwise sleep for 30
	// seconds.
	for _, pid := range []int{got.RunnerPID, got.MoshiPID} {
		pid := pid
		if pid != 0 {
			t.Cleanup(func() { _ = syscall.Kill(-pid, syscall.SIGKILL) })
		}
	}
	if got.RunnerPID == 0 || !approval.ProcessAlive(got.RunnerPID) || got.MoshiPID == 0 || !approval.ProcessAlive(got.MoshiPID) {
		t.Fatalf("runner PID %d, phone question PID %d; want both running", got.RunnerPID, got.MoshiPID)
	}
}
