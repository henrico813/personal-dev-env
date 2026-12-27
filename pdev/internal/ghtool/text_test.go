package ghtool

import (
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
	"pdev/internal/terminal"
)

// For pr edit the popup shows changed lines as "-old" and "+new". In a live
// edit popup, Markdown bullets ("- item") in the new body were shown too and
// looked like removed lines.
func TestEditChangesStopsBeforeBody(t *testing.T) {
	text := EditHeader + "Title:\n-old\n+new\n\nbody:\n- bullet\n"

	got := strings.Join(editChanges(text), "\n")

	if got != "-old\n+new" {
		t.Fatalf("changes %q", got)
	}
}

// Each of the eight gh pr actions keeps its popup and phone rows, and the user
// approves the request's full text. No GitHub card is high risk, so no GitHub
// popup shows "!".
func TestBuildPRCardKeepsScreens(t *testing.T) {
	cases := []struct {
		name     string
		approved approvedCommand
		want     []string
	}{
		{
			name: "create",
			approved: approvedCommand{
				Args:         []string{"pr", "create", "--draft"},
				Title:        "Fix login",
				Body:         "Adds a retry.",
				Repo:         "octo/app",
				ApprovalText: "gh pr create --draft",
			},
			want: []string{
				"create PR --draft",
				"octo/app",
				"app / fix login",
				"Fix login",
				"Adds a retry.",
			},
		},
		{
			name: "edit",
			approved: approvedCommand{
				Args:         []string{"pr", "edit", "12", "--title", "New title"},
				Title:        "New title",
				ApprovalText: EditHeader + "Title:\n-Old title\n+New title\n\nbody:\n- bullet\n",
				Repo:         "octo/app",
			},
			want: []string{
				"edit #12",
				"octo/app",
				"app / fix login",
				"New title",
				"-Old title",
				"+New title",
			},
		},
		{
			name: "comment",
			approved: approvedCommand{
				Args:         []string{"pr", "comment", "12"},
				Body:         "Looks good.\nShip it.",
				Repo:         "octo/app",
				PRTitle:      "Fix login",
				ApprovalText: "gh pr comment 12",
			},
			want: []string{
				"comment #12",
				"octo/app",
				"app / fix login",
				"Fix login",
				"Looks good.",
				"Ship it.",
			},
		},
		{
			name: "review",
			approved: approvedCommand{
				Args:         []string{"pr", "review", "12", "--approve"},
				Repo:         "octo/app",
				PRTitle:      "Fix login",
				ApprovalText: "gh pr review 12",
			},
			want: []string{
				"review #12 --approve",
				"octo/app",
				"app / fix login",
				"Fix login",
			},
		},
		{
			name: "merge",
			approved: approvedCommand{
				Directory:    "/srv/project",
				Args:         []string{"pr", "merge", "--squash", "12"},
				PRTitle:      "Fix login",
				ApprovalText: "gh pr merge 12",
			},
			want: []string{
				"merge #12 --squash",
				"dir: project",
				"app / fix login",
				"Fix login",
			},
		},
		{
			name: "merge with an unknown option and its value",
			approved: approvedCommand{
				Args:         []string{"pr", "merge", "12", "--squash", "--new-flag", "x"},
				Repo:         "octo/app",
				PRTitle:      "Fix login",
				ApprovalText: "gh pr merge 12",
			},
			want: []string{
				"merge #12 --squash --new-flag x",
				"octo/app",
				"app / fix login",
				"Fix login",
				"options: --squash --new-flag x",
			},
		},
		{
			name: "ready",
			approved: approvedCommand{
				Args:         []string{"pr", "ready", "12"},
				Repo:         "octo/app",
				ApprovalText: "gh pr ready 12",
			},
			want: []string{
				"ready #12",
				"octo/app",
				"app / fix login",
			},
		},
		{
			name: "close",
			approved: approvedCommand{
				Args:         []string{"pr", "close", "12", "--comment", "Not needed."},
				Body:         "Not needed.",
				Repo:         "octo/app",
				PRTitle:      "Fix login",
				ApprovalText: "gh pr close 12",
			},
			want: []string{
				"close #12",
				"octo/app",
				"app / fix login",
				"Fix login",
				"Not needed.",
			},
		},
		{
			name: "reopen",
			approved: approvedCommand{
				Args:         []string{"pr", "reopen", "12"},
				Repo:         "octo/app",
				PRTitle:      "Fix login",
				ApprovalText: "gh pr reopen 12",
			},
			want: []string{
				"reopen #12",
				"octo/app",
				"app / fix login",
				"Fix login",
			},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			card := buildCardOf(t, tc.approved)

			rec := &approval.Record{
				Card:         card,
				Workspace:    "app",
				SessionTitle: "fix login",
			}
			if got := approval.Summary(rec); !slices.Equal(got, tc.want) {
				t.Errorf("summary = %q, want %q", got, tc.want)
			}
			if card.Full != tc.approved.ApprovalText {
				t.Errorf("full = %q, want %q", card.Full, tc.approved.ApprovalText)
			}
			if card.Risk != approval.RiskNormal {
				t.Errorf("risk = %q, want %q", card.Risk, approval.RiskNormal)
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

// Hides this program's messages and answers the lookups of a prepare, with a
// pull request title longer than any screen and a base that has an open one.
func installGHForPrepare(t *testing.T) {
	t.Helper()
	discardStderr(t)
	approvaltest.FakeGH(t, approvaltest.GHAnswers("repo view", "owner/repo"),
		approvaltest.GHAnswers("pr view", strings.Repeat("long title ", 20)),
		approvaltest.GHAnswers("api graphql", `{"data":{"repository":{"defaultBranchRef":{"name":"main"},"pullRequests":{"totalCount":1}}}}`))
}

// The popup's header shares its row with the queue position, so on a
// 37-column screen it shows 28 characters of the first line beside "99 of 99".
// What is cut off there must be listed again below.
func TestCardRepeatsOptionsCutFromHeader(t *testing.T) {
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
			installGHForPrepare(t)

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
	installGHForPrepare(t)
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
			installGHForPrepare(t)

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
	installGHForPrepare(t)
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
			installGHForPrepare(t)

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
