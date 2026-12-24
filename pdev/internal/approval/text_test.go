package approval

import (
	"slices"
	"strings"
	"testing"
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
		name string
		rec  Record
		want []string
	}{
		{
			name: "create",
			rec: Record{
				Args:         []string{"pr", "create", "--draft"},
				Title:        "Fix login",
				Body:         "Adds a retry.",
				Repo:         "octo/app",
				ApprovalText: "gh pr create --draft",
			},
			want: []string{
				"create PR",
				"octo/app",
				"app / fix login",
				"Fix login",
				"Adds a retry.",
			},
		},
		{
			name: "edit",
			rec: Record{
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
			rec: Record{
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
			rec: Record{
				Args:         []string{"pr", "review", "12", "--approve"},
				Repo:         "octo/app",
				PRTitle:      "Fix login",
				ApprovalText: "gh pr review 12",
			},
			want: []string{
				"review #12",
				"octo/app",
				"app / fix login",
				"Fix login",
			},
		},
		{
			name: "merge",
			rec: Record{
				Shared:       Shared{Directory: "/srv/project"},
				Args:         []string{"pr", "merge", "--squash", "12"},
				PRTitle:      "Fix login",
				ApprovalText: "gh pr merge 12",
			},
			want: []string{
				"merge #12",
				"dir: project",
				"app / fix login",
				"Fix login",
			},
		},
		{
			name: "ready",
			rec: Record{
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
			rec: Record{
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
			rec: Record{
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
			tc.rec.Workspace, tc.rec.SessionTitle = "app", "fix login"

			card := BuildPRCard(tc.rec)

			if got := Summary(card, tc.rec.Shared); !slices.Equal(got, tc.want) {
				t.Errorf("summary = %q, want %q", got, tc.want)
			}
			if card.Full != tc.rec.ApprovalText {
				t.Errorf("full = %q, want %q", card.Full, tc.rec.ApprovalText)
			}
			if card.Risk != RiskNormal {
				t.Errorf("risk = %q, want %q", card.Risk, RiskNormal)
			}
		})
	}
}
