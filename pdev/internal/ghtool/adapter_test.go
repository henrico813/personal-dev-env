package ghtool

import (
	"bytes"
	"encoding/json"
	"io"
	"path/filepath"
	"reflect"
	"strings"
	"syscall"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// Sends one run message to the adapter mode in this process and returns its
// reply, with the exit code of the mode.
func serveRun(t *testing.T, action string, payload any) (runReply, int) {
	t.Helper()
	message, err := json.Marshal(map[string]any{
		"protocol":   adapterProtocol,
		"tool":       toolName,
		"action":     action,
		"directory":  t.TempDir(),
		"request_id": "req1",
		"payload":    payload,
	})
	if err != nil {
		t.Fatal(err)
	}
	var out bytes.Buffer
	code := serveAdapter([]string{"run"}, bytes.NewReader(message), &out)
	var reply runReply
	if err := json.Unmarshal(out.Bytes(), &reply); err != nil {
		t.Fatalf("run replied %q (%v), want one JSON object", out.String(), err)
	}
	return reply, code
}

// An approval can arrive after the agent's 90-second wait, and the runner
// that then starts the adapter may have a PATH without gh. The run must use
// the gh path saved with the request, in the request's directory, and save
// the output so the agent's rerun still prints the new PR's URL.
func TestRunUsesSavedGHWithoutPATH(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	discardStderr(t)
	// The fake gh prints a PR URL and the directory it runs in, and logs
	// each call.
	workdir := t.TempDir()
	gh, calls := approvaltest.FakeGH(t, "echo https://github.com/owner/repo/pull/7", approvaltest.GHLogsCall, "pwd")
	// An empty PATH, so only the saved gh path can work.
	t.Setenv("PATH", t.TempDir())
	rec := buildGitHubRecord(t, approval.Record{
		ID:        "late",
		State:     approval.StateApproved,
		Directory: workdir,
	}, approvedCommand{
		Args: []string{"pr", "create"},
		GH:   gh,
	})
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	first := reportOrRunOutput(rec.ID, findGitHubAdapter(t), io.Discard)
	var rerun strings.Builder
	second := reportOrRunOutput(rec.ID, findGitHubAdapter(t), &rerun)

	succeeded := first == 0 && second == 0
	printsURL := strings.Contains(rerun.String(), "pull/7")
	printsWorkdir := strings.Contains(rerun.String(), workdir)
	if !succeeded || !printsURL || !printsWorkdir {
		t.Fatalf("runs returned %d and %d, rerun printed %q", first, second, rerun.String())
	}
	if n := countCalls(t, calls); n != 1 {
		t.Fatalf("gh ran %d times", n)
	}
}

// The saved gh can move after the request is made, such as on an upgrade,
// and the runner's PATH may hold no other. The run must then be saved as a
// failure that changed nothing, so the agent reads why and --retry asks again.
func TestRunWithoutGHSavesUnchangedFailure(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	discardStderr(t)
	t.Setenv("PATH", t.TempDir())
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

	code := reportOrRunOutput(rec.ID, findGitHubAdapter(t), io.Discard)

	got, err := approval.LoadRecord(rec.ID)
	if err != nil {
		t.Fatal(err)
	}
	failed := code != 0 && got.Exit != 0
	savedRan := got.State == approval.StateRan
	namesGH := strings.Contains(got.Output, "cannot find gh")
	if !failed || !savedRan || !got.Unchanged || !namesGH {
		t.Fatalf("run returned %d, saved state %q, exit %d, unchanged %v, output %q; want a failed run that changed nothing and names gh", code, got.State, got.Exit, got.Unchanged, got.Output)
	}
}

// An upgrade moves gh, so the path saved with a request made before it is
// gone. A run must use the gh on PATH first, or every request approved across
// an upgrade fails.
func TestRunPrefersGHOnPATH(t *testing.T) {
	discardStderr(t)
	_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)
	moved := filepath.Join(t.TempDir(), "gh")

	reply, _ := serveRun(t, "ready", approvedCommand{Args: []string{"pr", "ready", "12"}, GH: moved})

	if reply.Exit != 0 || countCalls(t, calls) != 1 {
		t.Errorf("run replied %+v after %d gh calls, want exit 0 after 1", reply, countCalls(t, calls))
	}
}

// The run verb picks a merge by the action, not by the payload. A mismatch,
// or a payload that is not a gh pr command, must run nothing, or a merge
// could skip its stack checks or run in place of the approved command.
func TestRunRefusesPayloadItCannotTrust(t *testing.T) {
	cases := []struct {
		name    string
		action  string
		payload any
	}{
		{
			name:    "merge payload under another action",
			action:  "create",
			payload: approvedCommand{Args: []string{"pr", "merge", "12"}},
		},
		{
			name:    "merge action over another payload",
			action:  "merge",
			payload: approvedCommand{Args: []string{"pr", "close", "12"}},
		},
		{
			name:    "not a gh pr command",
			action:  "delete",
			payload: approvedCommand{Args: []string{"repo", "delete"}},
		},
		{
			name:    "not a saved command",
			action:  "merge",
			payload: "pr merge 12",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			discardStderr(t)
			_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)

			reply, code := serveRun(t, tc.action, tc.payload)

			replied := code == 0 && reply.Protocol == adapterProtocol
			failedUnchanged := reply.Exit != 0 && reply.Unchanged
			if !replied || !failedUnchanged || reply.Output == "" {
				t.Errorf("run returned %d with reply %+v, want a reply with a nonzero exit, unchanged and a reason", code, reply)
			}
			if n := countCalls(t, calls); n != 0 {
				t.Errorf("gh ran %d times, want 0", n)
			}
		})
	}
}

// pdev starts pde-gh with one JSON message and reads one JSON reply. A run
// must reply with gh's exit code and output and mark it unchanged, or pdev
// saves a failed gh as interrupted and --retry can never ask again.
func TestRunRepliesWithGHResult(t *testing.T) {
	discardStderr(t)
	_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall, "echo refused by GitHub", "exit 7")

	reply, code := serveRun(t, "ready", approvedCommand{Args: []string{"pr", "ready", "12"}})

	replied := code == 0 && reply.Protocol == adapterProtocol
	hasResult := reply.Exit == 7 && reply.Output == "refused by GitHub\n"
	if !replied || !hasResult || !reply.Unchanged {
		t.Errorf("run returned %d with reply %+v, want gh's exit 7 and output, unchanged", code, reply)
	}
	if n := countCalls(t, calls); n != 1 {
		t.Errorf("gh ran %d times, want 1", n)
	}
}

// The user matches the popup to the agent's message by the request ID, and
// approves the command the card shows. A prepare must put the ID pdev sent
// into the approval text and save the command as the payload, without
// running it.
func TestPrepareRepliesWithPayloadAndCard(t *testing.T) {
	discardStderr(t)
	// The fake gh answers the lookups and logs any other call.
	gh, calls := approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"),
		approvaltest.GHAnswers("pr view", "Ship it"), approvaltest.GHLogsCall)
	message := `{"protocol": 1, "tool": "github", "action": "ready", "directory": "` + t.TempDir() + `",
"request_id": "req-7", "input": {"Operation": "ready", "Target": "12", "Command": "gh pr ready 12", "Args": ["pr", "ready", "12"]}}`
	var out bytes.Buffer

	code := serveAdapter([]string{"prepare"}, strings.NewReader(message), &out)

	var reply struct {
		Protocol int
		Payload  approvedCommand
		Card     approval.Card
	}
	if err := json.Unmarshal(out.Bytes(), &reply); err != nil {
		t.Fatalf("prepare replied %q (%v), want one JSON object", out.String(), err)
	}
	replied := code == 0 && reply.Protocol == adapterProtocol
	showsID := strings.Contains(reply.Card.Full, "id: req-7\n")
	want := approvedCommand{
		Args:         []string{"pr", "ready", "12"},
		ApprovalText: reply.Card.Full,
		GH:           gh,
		Repo:         "owner/repo",
		PRTitle:      "Ship it",
	}
	if !replied || !showsID || !reflect.DeepEqual(reply.Payload, want) {
		t.Errorf("prepare returned %d with payload %+v and text %q, want %+v and the ID req-7", code, reply.Payload, reply.Card.Full, want)
	}
	if n := countCalls(t, calls); n != 0 {
		t.Errorf("gh ran %d commands besides lookups, want 0", n)
	}
}

// A registry file is what lets a program change GitHub, so pde-gh-write must
// not fall back to a program of its own. With no file for "github" it must
// file nothing and name the missing adapter.
func TestRequestWriteNeedsRegistryFile(t *testing.T) {
	env := setupFlow(t, "")
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())

	code := requestWrite([]string{"pr", "ready", "12"})

	want := `pde-gh-write: no approval adapter is registered for "github"`
	if code != exitFailed || !strings.Contains(env.output.String(), want) {
		t.Errorf("request returned %d with output %q, want %d and %q", code, env.output, exitFailed, want)
	}
	if waiting := len(approval.Queued()); waiting != 0 {
		t.Errorf("%d requests waiting, want none", waiting)
	}
}

// A rerun of a pending request restarts a runner that died. Saving the new
// runner's PID must not restart the four-hour expiry, or an agent rerunning
// a request whose runner keeps dying would keep it pending forever.
func TestRunnerRestartKeepsRequestAge(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The fake pde-pr-approve just sleeps, standing in for a runner waiting
	// for an answer and a phone question waiting on the phone.
	fake := approvaltest.WriteScript(t, t.TempDir(), "pde-pr-approve", "sleep 30")
	approvaltest.Replace(t, &runnerStart, startApproveRunner)
	approvaltest.Replace(t, &approveProgram, func() (string, error) { return fake, nil })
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
	// Kill both process groups at the end; they would otherwise sleep for 30
	// seconds.
	for _, pid := range []int{got.RunnerPID, got.MoshiPID} {
		pid := pid
		if pid != 0 {
			t.Cleanup(func() { _ = syscall.Kill(-pid, syscall.SIGKILL) })
		}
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
	// The fake pde-pr-approve just sleeps, standing in for a runner and a
	// phone question waiting for an answer. The real startApproveRunner
	// starts the runner.
	fake := approvaltest.WriteScript(t, t.TempDir(), "pde-pr-approve", "sleep 30")
	approvaltest.Replace(t, &runnerStart, startApproveRunner)
	approvaltest.Replace(t, &approveProgram, func() (string, error) { return fake, nil })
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
