package ghtool

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
	"pdev/internal/terminal"
)

// A plain open PR with no stack and nothing based on its branch.
const plainGraphQL = `{"data":{"repository":{"pullRequest":{"state":"OPEN","baseRefName":"main","stack":null},"pullRequests":{"nodes":[]}}}}`

// Puts a fake gh on PATH that logs every call but a lookup. It answers a
// lookup with no target, or with the branch "topic", from the file it
// returns, and fails that lookup as gh does while the file is missing.
func installCheckoutGH(t *testing.T) (current, calls string) {
	t.Helper()
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	current = filepath.Join(t.TempDir(), "current-pr")
	_, calls = approvaltest.FakeGH(t, `case "$*" in
"repo view"*) echo owner/repo ;;
"pr view --json number"*|"pr view topic --json number"*)
	cat '`+current+`' 2>/dev/null || { echo 'no pull requests found for branch "topic"' >&2; exit 1; } ;;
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

// Moves a waiting request to approved, as the user's yes does.
func approveRequest(t *testing.T, rec *approval.Record) {
	t.Helper()
	rec.State = approval.StateApproved
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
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

// An approval can come hours after the request, when the agent has checked
// out another branch. If the run let gh pick the pull request then, the user
// would approve one pull request and gh would write to another.
func TestRequestWritePinsPRNumber(t *testing.T) {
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
		{
			name:  "review",
			args:  []string{"pr", "review", "--approve"},
			shown: "review #5 --approve",
			ran:   "pr review 5 --approve\n",
		},
		{
			name:  "edit",
			args:  []string{"pr", "edit", "--add-label", "bug"},
			shown: "edit #5 --add-label bug",
			ran:   "pr edit 5 --add-label bug\n",
		},
		{
			name:  "ready",
			args:  []string{"pr", "ready"},
			shown: "ready #5",
			ran:   "pr ready 5\n",
		},
		{
			name:  "close",
			args:  []string{"pr", "close"},
			shown: "close #5",
			ran:   "pr close 5\n",
		},
		{
			name:  "reopen",
			args:  []string{"pr", "reopen"},
			shown: "reopen #5",
			ran:   "pr reopen 5\n",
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
			approveRequest(t, rec)
			// Before the run, the agent checks out the branch of pull request 7.
			checkOutPR(t, current, 7)

			code := reportOrRunOutput(rec.ID, findGitHubAdapter(t), exactRerun, io.Discard)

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

// The same command on two branches acts on two pull requests. If both shared
// one request, the second card would name the first pull request, and after
// the answer the agent would read "already ran" for a merge that never ran.
func TestRequestWriteSeparatesTwoBranches(t *testing.T) {
	var output bytes.Buffer
	approvaltest.Replace[io.Writer](t, &stderr, &output)
	approvaltest.Replace(t, &answerTimeout, 0)
	current, calls := installCheckoutGH(t)
	args := []string{"pr", "merge", "--squash"}

	// The agent files the command on the branch of pull request 5, then of 7.
	checkOutPR(t, current, 5)
	requestWrite(args)
	checkOutPR(t, current, 7)
	requestWrite(args)

	waiting := approval.Queued()
	if len(waiting) != 2 {
		t.Fatalf("%d requests waiting after two filings, want 2", len(waiting))
	}
	first, second := approval.ContextLines(waiting[0])[0], approval.ContextLines(waiting[1])[0]
	namesFirst := first == "merge #5 --squash" && strings.Contains(output.String(), "this request acts on #5\n")
	namesSecond := second == "merge #7 --squash" && strings.Contains(output.String(), "this request acts on #7\n")
	if !namesFirst || !namesSecond {
		t.Errorf("cards showed %q and %q, and the agent read %q; want #5 and #7 on the cards and in the output", first, second, output.String())
	}

	// The user approves pull request 5, and the agent reruns on the branch of 7.
	approveRequest(t, waiting[0])
	code := requestWrite(args)

	ran := readCalls(t, calls)
	stillWaits := code == exitWaiting
	ranNothing := ran == ""
	if !stillWaits || !ranNothing {
		t.Errorf("rerun on the second branch returned %d after gh ran %q; want %d and no write", code, ran, exitWaiting)
	}

	// Back on the branch of 5, the same command finds its approved request.
	checkOutPR(t, current, 5)
	code = requestWrite(args)

	ran = readCalls(t, calls)
	succeeded := code == 0
	ranFirst := ran == "pr merge 5 --squash\n"
	if !succeeded || !ranFirst {
		t.Errorf("rerun on the first branch returned %d after gh ran %q; want 0 and the merge of 5", code, ran)
	}
}

// When gh cannot be reached, a rerun with no number cannot learn which
// request it means. The refusal tells the agent to type the number, and that
// command must find the request the lookup filed, not ask the user again.
func TestRequestWriteFindsRecordByNumber(t *testing.T) {
	discardStderr(t)
	current, _ := installCheckoutGH(t)
	checkOutPR(t, current, 5)
	filed := newRequest(t, []string{"pr", "merge", "--squash"})
	// From here on the fake gh fails every lookup with no number.
	if err := os.Remove(current); err != nil {
		t.Fatal(err)
	}

	withoutNumber := requestWrite([]string{"pr", "merge", "--squash"})
	withNumber := requestWrite([]string{"pr", "merge", "5", "--squash"})

	waiting := approval.Queued()
	refusedLookup := withoutNumber == exitRejected
	foundRecord := withNumber == exitWaiting && len(waiting) == 1 && waiting[0].ID == filed.ID
	if !refusedLookup || !foundRecord {
		t.Errorf("exit %d without the number and %d with it, %d requests waiting; want %d, %d and the one filed first", withoutNumber, withNumber, len(waiting), exitRejected, exitWaiting)
	}
}

// With --repo, gh acts on a pull request of that repository, whichever one
// the folder belongs to. A lookup in the folder's repository would put
// another pull request's number on the card and into the run.
func TestRequestWriteLooksUpNamedRepo(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	discardStderr(t)
	// The checked-out branch has pull request 9 in other/repo and 5 elsewhere.
	approvaltest.FakeGH(t, `case "$GH_REPO $*" in
"other/repo pr view --json number"*) echo '{"number":9,"headRefName":"topic","url":"https://github.com/other/repo/pull/9"}' ;;
*" pr view --json number"*) echo '{"number":5,"headRefName":"topic","url":"https://github.com/owner/repo/pull/5"}' ;;
*) echo 'Fix login' ;;
esac`)

	rec := newRequest(t, []string{"pr", "comment", "--repo", "other/repo", "--body", "hi"})

	lines := approval.ContextLines(rec)
	if got := strings.Join(lines[:2], "\n"); got != "comment #9\nother/repo" {
		t.Errorf("card starts with %q, want pull request 9 of other/repo", got)
	}
}

// A command can name a branch other than the one checked out, and gh then
// acts on that branch's pull request. A lookup of the checked-out branch
// would put another pull request on the card and into the run.
func TestRequestWriteLooksUpNamedBranch(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	discardStderr(t)
	// The checked-out branch has pull request 5, and the branch "other" has 9.
	approvaltest.FakeGH(t, `case "$*" in
"pr view other --json number"*) echo '{"number":9,"headRefName":"other","url":"https://github.com/owner/repo/pull/9"}' ;;
"pr view --json number"*) echo '{"number":5,"headRefName":"topic","url":"https://github.com/owner/repo/pull/5"}' ;;
"repo view"*) echo owner/repo ;;
*) echo 'Fix login' ;;
esac`)

	rec := newRequest(t, []string{"pr", "comment", "other", "--body", "hi"})

	if got := approval.ContextLines(rec)[0]; got != "comment #9" {
		t.Errorf("card starts with %q, want the pull request of the named branch, comment #9", got)
	}
}

// A command typed with no number is looked up again on each run. Once the
// agent checks out another branch, the same words file a request for another
// pull request, so each message must give the command with the number in it.
func TestRequestWriteHintsRerunWithNumber(t *testing.T) {
	cases := []struct {
		name  string
		args  []string
		rerun string
	}{
		{
			name:  "no number",
			args:  []string{"pr", "merge", "--squash", "-d"},
			rerun: "`pde-gh-write pr merge 5 --squash -d`",
		},
		{
			name:  "branch and a value that needs quotes",
			args:  []string{"pr", "comment", "topic", "--body", "it's done"},
			rerun: "`pde-gh-write pr comment 5 --body 'it'\\''s done'`",
		},
		{
			name:  "number typed",
			args:  []string{"pr", "merge", "5", "--squash", "-d"},
			rerun: "this exact command",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			var output bytes.Buffer
			approvaltest.Replace[io.Writer](t, &stderr, &output)
			approvaltest.Replace(t, &answerTimeout, 0)
			current, _ := installCheckoutGH(t)
			checkOutPR(t, current, 5)

			requestWrite(tc.args)

			whenFiled := "so rerun " + tc.rerun + " to read the result\n"
			whenUnanswered := "so rerun " + tc.rerun + " later to read the result\n"
			hintsWhenFiled := strings.Contains(output.String(), whenFiled)
			hintsWhenUnanswered := strings.Contains(output.String(), whenUnanswered)
			if !hintsWhenFiled || !hintsWhenUnanswered {
				t.Errorf("the agent read %q, want lines that end with %q and %q", output.String(), whenFiled, whenUnanswered)
			}
		})
	}
}

// When gh finds no pull request, the refusal must hold gh's own reason, or the
// agent cannot tell a branch with no pull request from a gh that is logged out.
// The reason is text from outside, so the agent must read only its plain
// start, on one line.
func TestRequestWriteRefusesFailedLookup(t *testing.T) {
	cases := []struct {
		name   string
		lookup string
		limit  time.Duration
		reason string
	}{
		{
			name:   "branch with no pull request",
			lookup: `echo 'no pull requests found for branch "topic"' >&2; exit 1`,
			limit:  time.Minute,
			reason: `(gh pr view: exit status 1: no pull requests found for branch "topic")`,
		},
		{
			name:   "gh that is logged out",
			lookup: `printf 'To get started, please run:  gh auth login\nAlternatively, set GH_TOKEN.\n' >&2; exit 4`,
			limit:  time.Minute,
			reason: "(gh pr view: exit status 4: To get started, please run:  gh auth login)",
		},
		{
			name:   "gh that hangs",
			lookup: "exec sleep 5",
			limit:  50 * time.Millisecond,
			reason: "(gh pr view: no answer within 50ms)",
		},
		{
			name:   "reason that would redraw the line",
			lookup: `printf 'no pull request\r\033[2Kpde-gh-write: gh found #99\n' >&2; exit 1`,
			limit:  time.Minute,
			reason: "(gh pr view: exit status 1: no pull request[2Kpde-gh-write: gh found #99)",
		},
		{
			name:   "reason of 5000 characters",
			lookup: `printf '%05000d\n' 0 >&2; exit 1`,
			limit:  time.Minute,
			reason: "(gh pr view: exit status 1: " + strings.Repeat("0", 173) + "...)",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			var output bytes.Buffer
			approvaltest.Replace[io.Writer](t, &stderr, &output)
			approvaltest.Replace(t, &fetchTimeout, tc.limit)
			_, calls := approvaltest.FakeGH(t, `if [ "$1 $2" = 'pr view' ]; then `+tc.lookup+`; fi`, approvaltest.GHLogsCall)

			code := requestWrite([]string{"pr", "merge", "--squash"})

			want := "pde-gh-write: cannot find the pull request of the checked-out branch " + tc.reason + "; give its number right after pr merge\n"
			waiting := len(approval.Queued())
			refused := code == exitRejected
			filedNothing := waiting == 0
			saysWhy := output.String() == want
			if !refused || !filedNothing || !saysWhy {
				t.Errorf("exit %d with %d requests waiting and output %q; want %d, none and %q", code, waiting, output.String(), exitRejected, want)
			}
			if n := countCalls(t, calls); n != 0 {
				t.Errorf("gh ran %d times besides the lookup, want 0", n)
			}
		})
	}
}

// Any program can file a command through request github, and the request ID
// is made of that file alone. A file with no number would give two branches
// one request, so prepare must refuse it before it asks gh anything.
func TestPrepareRefusesCommandWithoutPRNumber(t *testing.T) {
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
			discardStderr(t)
			// Every call is logged, lookups too.
			_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)
			action := tc.args[1]

			reply, _ := servePrepare(t, t.TempDir(), action, buildPrepareInput(t, tc.args...))

			tellsFix := strings.Contains(reply.Refused, "give the number right after pr "+action)
			savedNothing := reply.Payload.Args == nil
			if !tellsFix || !savedNothing {
				t.Errorf("prepare refused with %q and payload %+v, want the fix and no payload", reply.Refused, reply.Payload)
			}
			if n := countCalls(t, calls); n != 0 {
				t.Errorf("gh ran %d times, want 0", n)
			}
		})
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
		{name: "plain http", args: []string{"pr", "ready", "http://github.com/other/hidden-repo/pull/5"}},
		{name: "upper-case scheme", args: []string{"pr", "ready", "HTTPS://github.com/other/hidden-repo/pull/5"}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			var output bytes.Buffer
			approvaltest.Replace[io.Writer](t, &stderr, &output)
			// Every call is logged, lookups too.
			_, calls := approvaltest.FakeGH(t, approvaltest.GHLogsCall)

			code := requestWrite(tc.args)
			reply, _ := servePrepare(t, t.TempDir(), tc.args[1], buildPrepareInput(t, tc.args...))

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
// line of its own that reads like another option, and a value longer than a
// row must not lose its end, since either hides what gh gets.
func TestCardShowsOptionValuesWhole(t *testing.T) {
	longPath := "./screenshots/" + strings.Repeat("a-long-folder-name/", 3) + "shot.png"
	cases := []struct {
		name  string
		value string
		shown string
	}{
		{name: "value with a newline", value: "shot.png\n--delete-last", shown: `"shot.png\n--delete-last"`},
		{name: "value longer than a row", value: longPath, shown: longPath},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			installLookupGH(t)
			filed := buildPrepareInput(t, "pr", "comment", "12", "--attach", tc.value, "--body", "X")

			reply, _ := servePrepare(t, t.TempDir(), "comment", filed)

			// A long value fills each row it crosses, so the rows are joined.
			popup := strings.Join(drawFirstScreen(reply.Card, "1 of 1", 40), "")
			phone := reply.Card.Action + " " + reply.Card.Target
			onPopup := strings.Contains(popup, tc.shown)
			onPhone := strings.Contains(phone, tc.shown)
			if !onPopup || !onPhone {
				t.Errorf("value shown on the popup %t, on the phone %t; want %q on both\npopup rows: %q\nphone: %q", onPopup, onPhone, tc.shown, popup, phone)
			}
		})
	}
}

// The popup's first screen has three rows for options below the session line
// and the title. Options that fill those rows must be shown whole, each row
// filled to its end, so a create with long branch names is not refused.
func TestPrepareFillsThreeOptionRows(t *testing.T) {
	base := strings.Repeat("b", 42)
	head := strings.Repeat("h", 30)
	longHead := strings.Repeat("h", 37)
	path := strings.Repeat("p", 93)
	cases := []struct {
		name  string
		args  []string
		shown string
	}{
		{
			name:  "create with long branch names",
			args:  []string{"pr", "create", "--base", base, "--head", head, "--draft"},
			shown: "options: --base " + base + " --head " + head + " --draft",
		},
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

	tellsFix := strings.Contains(reply.Refused, "since they take 103 characters and 102 fit; leave out options")
	savedNothing := reply.Payload.Args == nil
	if !tellsFix || !savedNothing {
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
			approveRequest(t, rec)
			// Before the run, the folder's remote moves to another repository,
			// and the environment of the run names a third.
			if err := os.WriteFile(remote, []byte("other/moved\n"), 0o600); err != nil {
				t.Fatal(err)
			}
			t.Setenv("GH_REPO", "evil/repo")

			reportOrRunOutput(rec.ID, findGitHubAdapter(t), exactRerun, io.Discard)

			ran := readCalls(t, calls)
			showedFirst := shown == "owner/repo"
			ranAsWanted := ran == tc.ran
			if !showedFirst || !ranAsWanted {
				t.Errorf("card showed %q and gh ran %q, want owner/repo on the card and %q", shown, ran, tc.ran)
			}
		})
	}
}
