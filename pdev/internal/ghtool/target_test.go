package ghtool

import (
	"bytes"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
	"pdev/internal/terminal"
)

// A plain open PR with no stack and nothing based on its branch.
const plainGraphQL = `{"data":{"repository":{"pullRequest":{"state":"OPEN","baseRefName":"main","stack":null},"pullRequests":{"nodes":[]}}}}`

// Puts a fake gh on PATH that logs every call but a lookup. It answers a
// lookup with no target, or with the branch "topic", from the file it
// returns, and fails that lookup while the file is missing.
func installCheckoutGH(t *testing.T) (current, calls string) {
	t.Helper()
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	current = filepath.Join(t.TempDir(), "current-pr")
	_, calls = approvaltest.FakeGH(t, `case "$*" in
"repo view"*) echo owner/repo ;;
"pr view --json number"*|"pr view topic --json number"*) cat '`+current+`' 2>/dev/null || exit 1 ;;
"pr view "*" --json number"*) echo "{\"number\":$3,\"headRefName\":\"topic\",\"url\":\"https://github.com/owner/repo/pull/$3\"}" ;;
"pr view"*) echo 'Fix login' ;;
"api graphql"*) echo '`+plainGraphQL+`' ;;
*) echo "$*" >> "$log" ;;
esac`)
	return current, calls
}

// Makes number the pull request of the branch the fake gh has checked out.
func checkOutPR(t *testing.T, current string, number int) {
	t.Helper()
	view := fmt.Sprintf(`{"number":%d,"headRefName":"topic","url":"https://github.com/owner/repo/pull/%d"}`, number, number)
	if err := os.WriteFile(current, []byte(view), 0o600); err != nil {
		t.Fatal(err)
	}
}

// An approval can come hours after the request, when the agent has checked
// out another branch. If the run let gh pick the pull request then, the user
// would approve one pull request and gh would merge or comment on another.
func TestPreparePinsPRNumberBeforeApproval(t *testing.T) {
	cases := []struct {
		name  string
		args  []string
		shown string
		ran   string
	}{
		{
			name:  "merge with no number",
			args:  []string{"pr", "merge", "--squash"},
			shown: "merge #5 --squash",
			ran:   "pr merge 5 --squash\n",
		},
		{
			name:  "comment with no number",
			args:  []string{"pr", "comment", "--body", "hi"},
			shown: "comment #5",
			ran:   "pr comment 5 --body hi\n",
		},
		{
			name:  "comment by branch after an option",
			args:  []string{"pr", "comment", "--edit-last", "topic", "--body", "hi"},
			shown: "comment #5 --edit-last",
			ran:   "pr comment 5 --edit-last --body hi\n",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			discardStderr(t)
			current, calls := installCheckoutGH(t)
			// The request is made on the branch of pull request 5.
			checkOutPR(t, current, 5)
			rec := newRequest(t, tc.args)
			shown := approval.ContextLines(rec)[0]
			rec.State = approval.StateApproved
			if err := rec.SaveChange(); err != nil {
				t.Fatal(err)
			}
			// Before the run, the agent checks out the branch of pull request 7.
			checkOutPR(t, current, 7)

			code := requestWrite(tc.args)

			ran := readCalls(t, calls)
			succeeded := code == 0
			showedPinned := shown == tc.shown
			ranPinned := ran == tc.ran
			if !succeeded || !showedPinned || !ranPinned {
				t.Errorf("exit %d, card showed %q and gh ran %q; want exit 0, %q and %q", code, shown, ran, tc.shown, tc.ran)
			}
		})
	}
}

// A command with no number on a branch that has no pull request names
// nothing to approve. Filing it would ask the user to approve whichever pull
// request the branch has when the run starts.
func TestPrepareRefusesCommandWithoutFindablePR(t *testing.T) {
	var output bytes.Buffer
	approvaltest.Replace[io.Writer](t, &stderr, &output)
	// No pull request is checked out, so the fake gh fails the lookup.
	_, calls := installCheckoutGH(t)

	code := requestWrite([]string{"pr", "merge", "--squash"})

	waiting := len(approval.Queued())
	tellsFix := strings.Contains(output.String(), "give its number right after pr merge")
	refused := code == exitRejected
	filedNothing := waiting == 0
	if !refused || !filedNothing || !tellsFix {
		t.Errorf("exit %d with %d requests waiting and output %q; want %d, none and the fix", code, waiting, output.String(), exitRejected)
	}
	if ran := readCalls(t, calls); ran != "" {
		t.Errorf("gh ran %q, want no call besides lookups", ran)
	}
}

// gh takes the repository from a pull request URL, even with --repo, so the
// card would name one repository and gh would write to another. Such a
// command must be refused before gh is started at all.
func TestPrepareRefusesURLTarget(t *testing.T) {
	url := "https://github.com/other/hidden-repo/pull/5"
	cases := []struct {
		name string
		args []string
	}{
		{name: "comment with repo", args: []string{"pr", "comment", url, "--repo", "owner/shown-repo", "--body", "hi"}},
		{name: "comment without repo", args: []string{"pr", "comment", url, "--body", "hi"}},
		{name: "merge with repo", args: []string{"pr", "merge", url, "--repo", "owner/shown-repo", "--squash"}},
		{name: "merge without repo", args: []string{"pr", "merge", "--squash", url}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			var output bytes.Buffer
			approvaltest.Replace[io.Writer](t, &stderr, &output)
			// Every call is logged, lookups too.
			_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)
			filed := fmt.Sprintf(`{"args": ["%s"]}`, strings.Join(tc.args, `", "`))

			code := requestWrite(tc.args)
			reply, _ := servePrepare(t, t.TempDir(), tc.args[1], filed)

			fix := "give the number and --repo OWNER/REPO instead"
			refusedWrite := code == exitRejected && strings.Contains(output.String(), fix)
			refusedPrepare := strings.Contains(reply.Refused, fix) && reply.Card.Full == ""
			waiting := len(approval.Queued())
			filedNothing := waiting == 0
			if !refusedWrite || !refusedPrepare || !filedNothing {
				t.Errorf("exit %d with output %q, prepare refused with %q, %d requests waiting; want both refused with the fix and none waiting", code, output.String(), reply.Refused, waiting)
			}
			if n := countCalls(t, calls); n != 0 {
				t.Errorf("gh ran %d times, want 0", n)
			}
		})
	}
}

// An option can turn a comment into a delete, or a merge into one that skips
// branch protection. The popup's first screen and the phone question, which
// is the card's context lines, must hold every option under a long title.
func TestCardShowsOptionsWhereUserAnswers(t *testing.T) {
	longBody := strings.Repeat("x", 2000)
	cases := []struct {
		name    string
		args    []string
		options []string
	}{
		{name: "delete last comment", args: []string{"pr", "comment", "12", "--delete-last", "--yes"}, options: []string{"--delete-last", "--yes"}},
		{name: "edit last comment", args: []string{"pr", "comment", "12", "--edit-last", "--body", "X"}, options: []string{"--edit-last"}},
		{name: "approving review", args: []string{"pr", "review", "12", "--approve", "--body", "X"}, options: []string{"--approve"}},
		{name: "merge past protection", args: []string{"pr", "merge", "12", "--admin", "--squash"}, options: []string{"--admin", "--squash"}},
		{name: "attached file", args: []string{"pr", "comment", "12", "--attach", "./shot.png", "--body", "X"}, options: []string{"--attach ./shot.png"}},
		{name: "create from commits", args: []string{"pr", "create", "--fill"}, options: []string{"--fill"}},
		{
			name:    "first line longer than the header",
			args:    []string{"pr", "merge", "12345", "--squash", "--delete-branch", "--admin", "--body", longBody},
			options: []string{"--squash", "--delete-branch", "--admin"},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			discardStderr(t)
			// The pull request's title is longer than any screen is wide.
			approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"),
				approvaltest.GHAnswers("pr view", strings.Repeat("long title ", 20)))
			rec := newRequest(t, tc.args)
			// A request from Herdr also shows who asked, which takes a row.
			rec.Workspace, rec.SessionTitle = "app", "fix login"

			lines, _ := terminal.PopupScreen(terminal.View{Request: rec, Queue: "1 of 1"}, 40, 16)
			popup := strings.Join(lines, "\n")
			phone := strings.Join(approval.ContextLines(rec), "\n")

			for _, option := range tc.options {
				onPopup := strings.Contains(popup, option)
				onPhone := strings.Contains(phone, option)
				if !onPopup || !onPhone {
					t.Errorf("option %s on the popup %t, on the phone %t; want both\npopup:\n%s\nphone:\n%s", option, onPopup, onPhone, popup, phone)
				}
			}
		})
	}
}

// The popup's first screen has three rows for options. A command that needs
// more would be approved with options the user never saw, so it is refused
// and the agent is told to shorten it.
func TestPrepareRefusesOptionsBeyondFirstScreen(t *testing.T) {
	discardStderr(t)
	approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"),
		approvaltest.GHAnswers("pr view", "Fix login"))
	input := `{"args": ["pr", "edit", "12", "--add-reviewer", "first-reviewer-name", "--add-reviewer",
"second-reviewer-name", "--add-label", "needs-a-long-label", "--add-assignee", "an-assignee-name",
"--base", "a-base-branch-with-a-long-name", "--milestone", "next-release"]}`

	reply, _ := servePrepare(t, t.TempDir(), "edit", input)

	tellsFix := strings.Contains(reply.Refused, "more options than the approval popup can show")
	savedNothing := reply.Payload.Args == nil
	if !tellsFix || !savedNothing {
		t.Errorf("prepare refused with %q and payload %+v, want the options refusal and no payload", reply.Refused, reply.Payload)
	}
}
