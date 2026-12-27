package ghtool

import (
	"slices"
	"strings"
	"testing"

	"pdev/internal/approval"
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
				Args:         []string{"pr", "close", "12"},
				Repo:         "octo/app",
				PRTitle:      "Fix login",
				ApprovalText: "gh pr close 12",
			},
			want: []string{
				"close #12",
				"octo/app",
				"app / fix login",
				"Fix login",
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
