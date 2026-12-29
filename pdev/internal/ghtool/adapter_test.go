package ghtool

import (
	"bytes"
	"encoding/json"
	"io"
	"os"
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
	return serveRunFrom(t, t.TempDir(), action, payload)
}

// Sends a run message as serveRun does, for a request made in directory.
func serveRunFrom(t *testing.T, directory, action string, payload any) (runReply, int) {
	t.Helper()
	message, err := json.Marshal(map[string]any{
		"protocol":   adapterProtocol,
		"tool":       toolName,
		"action":     action,
		"directory":  directory,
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
// the gh path saved with the request, or every late approval fails.
func TestRunUsesSavedGHWithoutPATH(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	discardStderr(t)
	gh, _ := approvaltest.FakeGH(t, "echo https://github.com/owner/repo/pull/7")
	// An empty PATH, so only the saved gh path can work.
	t.Setenv("PATH", t.TempDir())
	rec := buildGitHubRecord(t, approval.Record{
		ID:    approvaltest.MakeRecordID("late"),
		State: approval.StateApproved,
	}, approvedCommand{
		Args: []string{"pr", "create"},
		GH:   gh,
	})
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
	var output strings.Builder

	code := reportOrRunOutput(rec.ID, findGitHubAdapter(t), &output)

	succeeded := code == 0
	printsURL := strings.Contains(output.String(), "pull/7")
	if !succeeded || !printsURL {
		t.Fatalf("run returned %d and printed %q, want 0 and the saved gh's URL", code, output.String())
	}
}

// gh finds the repository from the folder it starts in, and the adapter
// program may be started from another one. The run must start gh in the folder
// its message names, or the approved command changes another repository.
func TestRunStartsGHInRequestDirectory(t *testing.T) {
	discardStderr(t)
	// The fake gh prints the folder it runs in.
	gh, _ := approvaltest.FakeGH(t, "pwd")
	workdir := t.TempDir()
	command := approvedCommand{Args: []string{"pr", "create"}, GH: gh}

	reply, _ := serveRunFrom(t, workdir, "create", command)

	succeeded := reply.Exit == 0
	printsWorkdir := strings.Contains(reply.Output, workdir)
	if !succeeded || !printsWorkdir {
		t.Fatalf("run replied %+v, want exit 0 and output with %s", reply, workdir)
	}
}

// If the run let gh pick the repository again, a remote or a GH_REPO changed
// after the approval would send the write, or a new pull request, to a
// repository the card never showed.
func TestRunNamesSavedRepoToGH(t *testing.T) {
	cases := []struct {
		name string
		args []string
		ran  string
	}{
		{name: "write to a pull request", args: []string{"pr", "ready", "12"}, ran: "repository <owner/repo> pr ready 12\n"},
		{
			name: "create",
			args: []string{"pr", "create", "--title", "T", "--body", "B"},
			ran:  "repository <owner/repo> pr create --title T --body B\n",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			t.Setenv("GH_REPO", "")
			discardStderr(t)
			remote := filepath.Join(t.TempDir(), "remote")
			// The fake gh logs each write with the repository it was told to use.
			_, calls := approvaltest.FakeGH(t, `case "$*" in
"repo view"*) cat '`+remote+`' ;;
"pr view"*) echo 'Fix login' ;;
*) echo "repository <$GH_REPO> $*" >> "$log" ;;
esac`)
			if err := os.WriteFile(remote, []byte("owner/repo\n"), 0o600); err != nil {
				t.Fatal(err)
			}
			rec := newRequest(t, tc.args)
			shown := approval.ContextLines(rec)[1]
			rec.State = approval.StateApproved
			if err := rec.SaveChange(); err != nil {
				t.Fatal(err)
			}
			// Before the run, the folder's remote moves to another repository,
			// and the environment of the run names a third.
			if err := os.WriteFile(remote, []byte("other/moved\n"), 0o600); err != nil {
				t.Fatal(err)
			}
			t.Setenv("GH_REPO", "evil/repo")

			reportOrRunOutput(rec.ID, findGitHubAdapter(t), io.Discard)

			ran := readCalls(t, calls)
			showedFirst := shown == "owner/repo"
			ranAsWanted := ran == tc.ran
			if !showedFirst || !ranAsWanted {
				t.Errorf("card showed %q and gh ran %q, want owner/repo on the card and %q", shown, ran, tc.ran)
			}
		})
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
		ID:    approvaltest.MakeRecordID("moved"),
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

	ghCalls := countCalls(t, calls)
	succeeded := reply.Exit == 0
	ranOnce := ghCalls == 1
	if !succeeded || !ranOnce {
		t.Errorf("run replied %+v after %d gh calls, want exit 0 after 1", reply, ghCalls)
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
			givesReason := reply.Output != ""
			if !replied || !failedUnchanged || !givesReason {
				t.Errorf("run returned %d with reply %+v, want a reply with a nonzero exit, unchanged and a reason", code, reply)
			}
			if n := countCalls(t, calls); n != 0 {
				t.Errorf("gh ran %d times, want 0", n)
			}
		})
	}
}

// What a prepare reply holds, with its payload decoded as the gh command.
type preparedReply struct {
	Protocol int
	Payload  approvedCommand
	Card     approval.Card
	Refused  string
}

// Sends one prepare message with input, for a request made in directory, to
// the adapter mode in this process, and returns its reply with the exit code.
func servePrepare(t *testing.T, directory, action, input string) (preparedReply, int) {
	t.Helper()
	message, err := json.Marshal(map[string]any{
		"protocol":   adapterProtocol,
		"tool":       toolName,
		"action":     action,
		"directory":  directory,
		"request_id": "req-7",
		"input":      json.RawMessage(input),
	})
	if err != nil {
		t.Fatal(err)
	}
	var out bytes.Buffer
	code := serveAdapter([]string{"prepare"}, bytes.NewReader(message), &out)
	var reply preparedReply
	if err := json.Unmarshal(out.Bytes(), &reply); err != nil {
		t.Fatalf("prepare replied %q (%v), want one JSON object", out.String(), err)
	}
	return reply, code
}

// Returns the input of a prepare message for args, as request github reads
// it from a file.
func buildPrepareInput(t *testing.T, args ...string) string {
	t.Helper()
	filed, err := json.Marshal(map[string]any{"args": args})
	if err != nil {
		t.Fatal(err)
	}
	return string(filed)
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

	reply, code := servePrepare(t, t.TempDir(), "ready", `{"args": ["pr", "ready", "12"]}`)

	replied := code == 0 && reply.Protocol == adapterProtocol
	showsID := strings.Contains(reply.Card.Full, "id: req-7\n")
	want := approvedCommand{
		Args:         []string{"pr", "ready", "12"},
		ApprovalText: reply.Card.Full,
		GH:           gh,
		Repo:         "owner/repo",
		PRTitle:      "Ship it",
	}
	savesCommand := reflect.DeepEqual(reply.Payload, want)
	if !replied || !showsID || !savesCommand {
		t.Errorf("prepare returned %d with payload %+v and text %q, want %+v and the ID req-7", code, reply.Payload, reply.Card.Full, want)
	}
	if n := countCalls(t, calls); n != 0 {
		t.Errorf("gh ran %d commands besides lookups, want 0", n)
	}
}

// Any agent can write the file a prepare reads, and gh runs the arguments
// in it. A prepare must show and save what those arguments say, or the user
// approves one text and gh posts another.
func TestPrepareShowsAndSavesFiledArgs(t *testing.T) {
	discardStderr(t)
	approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"),
		approvaltest.GHAnswers("pr view", "Ship it"))
	input := `{"Operation": "comment", "Title": "shown title", "HasTitle": true,
"Body": "shown text", "HasBody": true, "Command": "gh pr comment 21 --body shown text",
"Args": ["pr", "comment", "21", "--body", "hidden text"]}`

	reply, _ := servePrepare(t, t.TempDir(), "comment", input)

	shown := reply.Card.Full + "\n" + reply.Card.Subject + "\n" + reply.Card.Preview.Text
	showsPostedText := strings.Contains(reply.Card.Full, "hidden text") && reply.Card.Preview.Text == "hidden text"
	showsOtherText := strings.Contains(shown, "shown t")
	savesPostedText := reply.Payload.Body == "hidden text" && reply.Payload.Title == ""
	if !showsPostedText || showsOtherText || !savesPostedText {
		t.Errorf("prepare showed %q and saved %+v, want only the text of the arguments", shown, reply.Payload)
	}
}

// Pull request text is public once gh posts it, whichever program filed the
// request. A prepare must refuse text the checkout's ci/scan refuses, in the
// words pde-gh-write prints, before anyone is asked.
func TestPrepareRefusesTextFailingCheckoutScan(t *testing.T) {
	discardStderr(t)
	_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)
	repo := initScannedCheckout(t)
	input := `{"args": ["pr", "create", "--title", "Add a setting", "--body", "a hint of it"]}`

	reply, _ := servePrepare(t, repo, "create", input)

	want := "ci/scan found private text; line 1 is the title:\nprivate-term text:3\nreplace it and ask again"
	refused := reply.Refused == want
	savedNothing := reply.Payload.Args == nil
	if !refused || !savedNothing {
		t.Errorf("prepare refused with %q and payload %+v, want %q and no payload", reply.Refused, reply.Payload, want)
	}
	if n := countCalls(t, calls); n != 0 {
		t.Errorf("gh ran %d times, want 0", n)
	}
}

// The run picks a merge, with its stack steps, by the action. A prepare must
// refuse an action that is not the gh subcommand, or the record would name
// one command to the user and hold another.
func TestPrepareRefusesActionOtherThanSubcommand(t *testing.T) {
	discardStderr(t)
	approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"))

	reply, code := servePrepare(t, t.TempDir(), "comment", `{"args": ["pr", "merge", "12"]}`)

	replied := code == 0
	namesBoth := strings.Contains(reply.Refused, `"comment"`) && strings.Contains(reply.Refused, `"merge"`)
	savedNothing := reply.Payload.Args == nil
	if !replied || !namesBoth || !savedNothing {
		t.Errorf("prepare returned %d, refused with %q and payload %+v, want a refusal naming both and no payload", code, reply.Refused, reply.Payload)
	}
}

// The program that files a request reads a body file once, in its own
// folder. A prepare must refuse a body file path, or it would read another
// file than the one the agent named, and show a file the agent never sent.
func TestPrepareRefusesBodyFilePath(t *testing.T) {
	discardStderr(t)
	approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"))
	body := filepath.Join(t.TempDir(), "body.md")
	if err := os.WriteFile(body, []byte("text on disk"), 0o600); err != nil {
		t.Fatal(err)
	}
	input, err := json.Marshal(map[string]any{"args": []string{"pr", "comment", "12", "--body-file", body}})
	if err != nil {
		t.Fatal(err)
	}

	reply, _ := servePrepare(t, t.TempDir(), "comment", string(input))

	refused := reply.Refused != ""
	readFile := strings.Contains(reply.Card.Full, "text on disk")
	if !refused || readFile {
		t.Errorf("prepare refused with %q and showed %q, want a refusal that reads no file", reply.Refused, reply.Card.Full)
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
	failed := code == exitFailed
	namesAdapter := strings.Contains(env.output.String(), want)
	if !failed || !namesAdapter {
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
	approvaltest.Replace(t, &approveProgram, func() string { return fake })
	// The saved runner PID belongs to a process that has already exited, and
	// the request was made three hours ago.
	saved := time.Now().Add(-3 * time.Hour).Round(0)
	rec := buildGitHubRecord(t, approval.Record{
		ID:        approvaltest.MakeRecordID("dead"),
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
	approvaltest.Replace(t, &approveProgram, func() string { return fake })
	discardStderr(t)

	rec := buildGitHubRecord(t, approval.Record{
		ID:    approvaltest.MakeRecordID("new"),
		State: approval.StatePending,
	}, approvedCommand{Args: []string{"pr", "comment", "12"}})
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}

	err := startWaitingPrograms(rec.ID)

	if err != nil {
		t.Fatal(err)
	}
	got, err := approval.LoadRecord(approvaltest.MakeRecordID("new"))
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
