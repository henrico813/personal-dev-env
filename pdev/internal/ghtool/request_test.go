package ghtool

import (
	"bytes"
	"io"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// The approver must see the text gh will post. A body file is read once and
// sent to gh on standard input, so later edits to the file cannot change what
// was approved. gh gives an option that takes a value the next argument,
// even one like --body=fake, and Parse once read that as the body, so the
// approver saw text gh never posted. pr close posts --comment as a comment.
func TestParseReadsEveryFlagForm(t *testing.T) {
	bodyPath := filepath.Join(t.TempDir(), "body.md")
	if err := os.WriteFile(bodyPath, []byte("file body"), 0o600); err != nil {
		t.Fatal(err)
	}
	stdin := bytes.NewBufferString("stdin body")
	cases := []struct {
		name                      string
		args                      []string
		title, body, repo, target string
		ghArgs                    []string
	}{
		{name: "title", args: []string{"pr", "create", "--title", "T"}, title: "T"},
		{name: "merge subject", args: []string{"pr", "merge", "12", "--subject", "S"}, title: "S", target: "12"},
		{name: "body file", args: []string{"pr", "comment", "12", "--body-file", bodyPath},
			body: "file body", target: "12", ghArgs: []string{"pr", "comment", "12", "--body-file", "-"}},
		{name: "body file equals before target", args: []string{"pr", "comment", "--body-file=" + bodyPath, "12"},
			body: "file body", target: "12", ghArgs: []string{"pr", "comment", "--body-file=-", "12"}},
		{name: "body from stdin", args: []string{"pr", "comment", "12", "-F", "-"},
			body: "stdin body", target: "12", ghArgs: []string{"pr", "comment", "12", "--body-file", "-"}},
		{name: "repo", args: []string{"pr", "edit", "12", "--repo", "o/r"}, repo: "o/r", target: "12"},
		{name: "option value that looks like body", args: []string{"pr", "edit", "12", "-b", "real", "--add-label", "--body=fake"},
			body: "real", target: "12"},
		{name: "close comment", args: []string{"pr", "close", "12", "--comment", "bye"}, body: "bye", target: "12"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			req, err := Parse(tc.args, stdin)

			if err != nil {
				t.Fatal(err)
			}
			ghArgs := tc.ghArgs
			if ghArgs == nil {
				ghArgs = tc.args
			}
			if req.Title != tc.title || req.Body != tc.body || req.Repo != tc.repo || req.Target != tc.target {
				t.Errorf("got title %q body %q repo %q target %q", req.Title, req.Body, req.Repo, req.Target)
			}
			if !slices.Equal(req.Args, ghArgs) {
				t.Errorf("gh args = %q, want %q", req.Args, ghArgs)
			}
		})
	}
}

// Browser writes, unknown operations, and incomplete flags must never reach
// approval. Nor may arguments whose meaning to gh is unclear: gh reads
// -bhello as the body hello, and Parse once missed it, so the approver saw a
// blank body. An unknown option may take a following --body=x as its value.
func TestParseRejectsUnsafeRequests(t *testing.T) {
	for _, args := range [][]string{
		{"pr", "create", "--web"},
		{"pr", "create", "-w"},
		{"pr", "publish", "12"},
		{"pr", "create", "--title"},
		{"pr", "comment", "12", "-bhello"},
		{"pr", "merge", "-dF", "/tmp/body.md", "12"},
		{"pr", "comment", "12", "-b=x"},
		{"pr", "edit", "12", "--new-flag", "--body=x"},
		{"pr", "reopen", "--", "12", "--comment=C"},
		{"pr", "create", "12", "--title", "T"},
	} {
		if _, err := Parse(args, nil); err == nil {
			t.Errorf("parse(%q) succeeded, want an error", args)
		}
	}
}

// gh takes the repository from a pull request URL, even with --repo. The
// refusal must name the number with --repo as the fix, on one plain line, or
// the agent would look the number up in its own folder's repository.
func TestParseRefusesURLAsPullRequest(t *testing.T) {
	url := "https://github.com/other/repo/pull/5\n\x1b[2K"

	_, err := Parse([]string{"pr", "comment", url, "--repo", "owner/repo", "--body", "hi"}, nil)

	if err == nil {
		t.Fatal("Parse accepted a URL as the pull request")
	}
	tellsFix := strings.Contains(err.Error(), "give the number and --repo OWNER/REPO instead")
	isOnePlainLine := !strings.ContainsAny(err.Error(), "\n\x1b")
	if !tellsFix || !isOnePlainLine {
		t.Errorf("Parse refused the URL with %q, want the fix on one line with no escape sequence", err)
	}
}

// An answer covers one exact request. Rewriting a body file and rerunning the
// same command line must need a new answer, not reuse the old approval.
func TestRequestIDChangesWithPostedText(t *testing.T) {
	env := setupFlow(t, "")
	bodyPath := filepath.Join(t.TempDir(), "body.md")
	args := []string{"pr", "comment", "12", "--body-file", bodyPath}
	if err := os.WriteFile(bodyPath, []byte("approved text"), 0o600); err != nil {
		t.Fatal(err)
	}
	approved := requestAndAnswer(t, args, approval.StateApproved)
	if err := os.WriteFile(bodyPath, []byte("rewritten text"), 0o600); err != nil {
		t.Fatal(err)
	}

	code := requestWrite(args)

	calls := countCalls(t, env.calls)
	isWaiting := code == exitWaiting
	ranGH := calls != 0
	if !isWaiting || ranGH {
		t.Fatalf("rerun returned %d after %d gh calls, want %d and none", code, calls, exitWaiting)
	}
	waiting := approval.Queued()
	if len(waiting) != 1 {
		t.Fatalf("%d requests waiting, want 1", len(waiting))
	}
	if waiting[0].ID == approved {
		t.Errorf("both body file contents got request ID %s", approved)
	}
}

// The popup, the phone and an edit's old text need the PR number even when
// options come first, as in gh pr edit --base main 12, where taking main as
// the PR would show the wrong one. An option the program does not know might
// take the number as its value, so that command is refused instead.
func TestFindsPRNumberAfterOptions(t *testing.T) {
	cases := []struct {
		name      string
		operation string
		args      []string
		target    string
		refused   bool
	}{
		{name: "edit option with value before number", operation: "edit", args: []string{"--base", "main", "12"}, target: "12"},
		{name: "edit option without value before number", operation: "edit", args: []string{"--remove-milestone", "12"}, target: "12"},
		{name: "merge option without value before number", operation: "merge", args: []string{"--squash", "12"}, target: "12"},
		{name: "merge -m takes no value", operation: "merge", args: []string{"-m", "12"}, target: "12"},
		{name: "unlisted option before number", operation: "edit", args: []string{"--new-flag", "12"}, refused: true},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			req, err := Parse(append([]string{"pr", tc.operation}, tc.args...), nil)

			refusedAsWanted := (err != nil) == tc.refused
			foundTarget := req.Target == tc.target
			if !refusedAsWanted || !foundTarget {
				t.Errorf("target = %q, error %v; want %q, refused %t", req.Target, err, tc.target, tc.refused)
			}
		})
	}
}

// With no number, gh acts on the pull request of the branch checked out when
// it runs, which may be another one than the user approved. Such a command
// must be refused with the way to get the number, before anything is filed.
func TestRequestWriteRefusesMissingPRNumber(t *testing.T) {
	cases := []struct {
		name string
		args []string
	}{
		{name: "merge", args: []string{"pr", "merge", "--squash"}},
		{name: "comment", args: []string{"pr", "comment", "--body", "hi"}},
		{name: "review", args: []string{"pr", "review", "--approve"}},
		{name: "edit", args: []string{"pr", "edit", "--add-label", "bug"}},
		{name: "ready", args: []string{"pr", "ready"}},
		{name: "close", args: []string{"pr", "close"}},
		{name: "reopen", args: []string{"pr", "reopen"}},
		{name: "branch named", args: []string{"pr", "merge", "topic", "--squash"}},
		// gh reads 05 as a branch name, and no pull request has the number 0.
		{name: "number with a leading zero", args: []string{"pr", "merge", "05", "--squash"}},
		{name: "number zero", args: []string{"pr", "merge", "0", "--squash"}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			var output bytes.Buffer
			approvaltest.Replace[io.Writer](t, &stderr, &output)
			// A command that is accepted by mistake fails here at once.
			approvaltest.Replace(t, &answerTimeout, 0)
			// Every call is logged, lookups too.
			_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)

			code := requestWrite(tc.args)

			fix := "gh pr view --json number prints the number for the checked-out branch, and gh pr view BRANCH --json number for another; run this command again with the number right after pr " + tc.args[1] + "\n"
			waiting := len(approval.Queued())
			refused := code == exitRejected
			tellsFix := strings.HasSuffix(output.String(), fix)
			filedNothing := waiting == 0
			if !refused || !tellsFix || !filedNothing {
				t.Errorf("exit %d with %d requests waiting and output %q; want %d, none and a line that ends with %q", code, waiting, output.String(), exitRejected, fix)
			}
			if n := countCalls(t, calls); n != 0 {
				t.Errorf("gh ran %d times, want 0", n)
			}
		})
	}
}

// Any program can file a command through request github, which never runs
// pde-gh-write. A filed command with no number must be refused there too, or
// the card would name no pull request and gh would pick one at the run.
func TestPrepareRefusesMissingPRNumber(t *testing.T) {
	discardStderr(t)
	// Every call is logged, lookups too.
	_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)

	reply, _ := servePrepare(t, t.TempDir(), "merge", buildPrepareInput(t, "pr", "merge", "--squash"))

	tellsFix := strings.Contains(reply.Refused, "with the number right after pr merge")
	savedNothing := reply.Payload.Args == nil
	if !tellsFix || !savedNothing {
		t.Errorf("prepare refused with %q and payload %+v, want the fix and no payload", reply.Refused, reply.Payload)
	}
	if n := countCalls(t, calls); n != 0 {
		t.Errorf("gh ran %d times, want 0", n)
	}
}
