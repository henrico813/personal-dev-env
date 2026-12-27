package ghtool

import (
	"bytes"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
	"pdev/internal/terminal"
)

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

// Draws the first screen of Herdr's popup for a card that a session in Herdr
// asked for, and returns its lines. The session line takes one row.
func drawFirstScreen(card approval.Card, queue string, cols int) []string {
	rec := &approval.Record{Card: card, Workspace: "app", SessionTitle: "fix login"}
	lines, _ := terminal.PopupScreen(terminal.View{Request: rec, Queue: queue}, cols, 16)
	return lines
}

// Answers the lookups of a prepare, with a pull request title longer than any
// screen is wide and a base branch that has an open pull request.
func installLookupGH(t *testing.T) {
	t.Helper()
	discardStderr(t)
	approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"),
		approvaltest.GHAnswers("pr view", strings.Repeat("long title ", 20)),
		approvaltest.GHAnswers("api graphql", `{"data":{"repository":{"defaultBranchRef":{"name":"main"},"pullRequests":{"totalCount":1}}}}`))
}

// The popup's header shares its row with the queue position, so at Herdr's
// 37 columns it shows 28 characters of the first line beside "99 of 99". An
// option or an emptied text cut off there must be listed again below, or the
// user never sees it.
func TestCardRepeatsOptionsHeaderCuts(t *testing.T) {
	cases := []struct {
		name  string
		args  []string
		shown string
	}{
		{
			name:  "first line of 28 characters",
			args:  []string{"pr", "merge", "1", "--squash", "--admin", "-d"},
			shown: "--admin -d",
		},
		{
			name:  "first line of 29 characters",
			args:  []string{"pr", "merge", "12", "--squash", "--admin", "-d"},
			shown: "--admin -d",
		},
		{
			name:  "options that fill one row of 37 characters",
			args:  []string{"pr", "merge", "12", "-s", "--auto", "--delete-branch", "-d"},
			shown: "options: -s --auto --delete-branch -d",
		},
		{
			name:  "options broken between words",
			args:  []string{"pr", "merge", "12345", "--squash", "--delete-branch", "--admin"},
			shown: "--admin",
		},
		{
			name:  "emptied body after two options",
			args:  []string{"pr", "edit", "12", "--add-label", "bug", "--add-label", "urgent", "--body", ""},
			shown: "empty body",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			installLookupGH(t)

			reply, _ := servePrepare(t, t.TempDir(), tc.args[1], buildPrepareInput(t, tc.args...))

			popup := strings.Join(drawFirstScreen(reply.Card, "99 of 99", 37), "\n")
			if !strings.Contains(popup, tc.shown) {
				t.Errorf("the popup cuts the end of the first line, want %q whole\n%s", tc.shown, popup)
			}
		})
	}
}

// An agent picks every option value. A value with a newline must not start a
// line of its own that reads like another option, since that hides what gh
// gets.
func TestCardQuotesOptionValueWithNewline(t *testing.T) {
	installLookupGH(t)
	filed := buildPrepareInput(t, "pr", "comment", "12", "--attach", "shot.png\n--delete-last", "--body", "X")

	reply, _ := servePrepare(t, t.TempDir(), "comment", filed)

	shown := `"shot.png\n--delete-last"`
	popup := strings.Join(drawFirstScreen(reply.Card, "1 of 1", 40), "\n")
	phone := reply.Card.Action + " " + reply.Card.Target
	onPopup := strings.Contains(popup, shown)
	onPhone := strings.Contains(phone, shown)
	if !onPopup || !onPhone {
		t.Errorf("value shown on the popup %t, on the phone %t; want %q on both\npopup:\n%s\nphone: %q", onPopup, onPhone, shown, popup, phone)
	}
}

// The popup's first screen has three rows for options below the session line
// and the title. Options that fill those rows must be shown whole, each row
// filled to its end, so a create with long branch names is not refused.
func TestPrepareFillsThreeOptionRows(t *testing.T) {
	base := strings.Repeat("b", 42)
	longHead := strings.Repeat("h", 37)
	path := strings.Repeat("p", 93)
	cases := []struct {
		name  string
		args  []string
		shown string
	}{
		{
			name:  "create whose options fill three rows",
			args:  []string{"pr", "create", "--base", base, "--head", longHead, "--draft"},
			shown: "options: --base " + base + " --head " + longHead + " --draft",
		},
		{
			name:  "options of 102 characters",
			args:  []string{"pr", "comment", "12", "--attach", path},
			shown: "options: --attach " + path,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			installLookupGH(t)

			reply, _ := servePrepare(t, t.TempDir(), tc.args[1], buildPrepareInput(t, tc.args...))

			// Each row is full, so the joined rows read as the option list.
			popup := strings.Join(drawFirstScreen(reply.Card, "1 of 1", 40), "")
			accepted := reply.Refused == ""
			showsAll := strings.Contains(popup, tc.shown)
			if !accepted || !showsAll {
				t.Errorf("prepare refused with %q and the popup rows read %q, want no refusal and %q", reply.Refused, popup, tc.shown)
			}
		})
	}
}

// A fourth option row falls off the popup's first screen, so the user would
// approve options the screen never showed. One character past three full
// rows must be refused, with the sizes, so the agent can shorten the command.
func TestPrepareRefusesOptionsBeyondFirstScreen(t *testing.T) {
	installLookupGH(t)
	path := strings.Repeat("p", 94)

	reply, _ := servePrepare(t, t.TempDir(), "comment", buildPrepareInput(t, "pr", "comment", "12", "--attach", path))

	tellsSizes := strings.Contains(reply.Refused, "103 characters and 102 fit")
	savedNothing := reply.Payload.Args == nil
	if !tellsSizes || !savedNothing {
		t.Errorf("prepare refused with %q and payload %+v, want the options refusal and no payload", reply.Refused, reply.Payload)
	}
}

// gh clears a title or a body that a command sets to nothing, and the card
// has no line for a text that is empty. The first line must say so in words
// on the popup and on the phone, or the user approves a change they cannot see.
func TestCardNamesEmptiedTitleAndBody(t *testing.T) {
	emptyFile := filepath.Join(t.TempDir(), "body.md")
	if err := os.WriteFile(emptyFile, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	cases := []struct {
		name  string
		args  []string
		shown string
	}{
		{name: "empty body", args: []string{"pr", "edit", "12", "--body", ""}, shown: "edit #12 empty body"},
		{name: "empty title", args: []string{"pr", "edit", "12", "--title="}, shown: "edit #12 empty title"},
		{name: "empty body file", args: []string{"pr", "comment", "12", "--body-file", emptyFile}, shown: "comment #12 empty body"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			installLookupGH(t)

			rec := newRequest(t, tc.args)

			popup := strings.Join(drawFirstScreen(rec.Card, "1 of 1", 40), "\n")
			phone := approval.ContextLines(rec)[0]
			onPopup := strings.Contains(popup, tc.shown)
			onPhone := phone == tc.shown
			if !onPopup || !onPhone {
				t.Errorf("popup shows it %t and the phone's first line is %q, want %q on both\n%s", onPopup, phone, tc.shown, popup)
			}
		})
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
