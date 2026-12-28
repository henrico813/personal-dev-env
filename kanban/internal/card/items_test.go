package card

import (
	"strings"
	"testing"
)

// A card whose Open Questions item Q2 has later lines, as hub ask files it.
const questionCard = "---\ntype: card\nstage: active\n---\n\n# DEMO-001 Sample card\n\n## Open Questions\n---\n\n- Q2 asked 2026-12-14: Flag name\n  Which name?\n  Recommended: A\n"

// A hub adds a Pick line by replacing Q2's first line with two lines. A
// lost head or later line loses the question, and a doubled head breaks
// its Q number.
func TestReplaceItemPutsLinesUnderTitle(t *testing.T) {
	tests := []struct {
		name    string
		newText string
	}{
		{
			name:    "title-only",
			newText: "Flag name\n  Pick: A",
		},
		{
			name:    "title-with-own-head",
			newText: "Q2 asked 2026-12-14: Flag name\n  Pick: A",
		},
	}
	want := strings.Replace(questionCard, "Flag name\n", "Flag name\n  Pick: A\n", 1)
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			item, err := FindItem(questionCard, "DEMO-001", OpenQuestions, "Q2")
			if err != nil {
				t.Fatal(err)
			}

			got, err := ReplaceItem(questionCard, item, tt.newText)

			if err != nil {
				t.Fatal(err)
			}
			if got != want {
				t.Errorf("card =\n%s\nwant\n%s", got, want)
			}
		})
	}
}

// A blank or unindented later line would end Q2 there and cut off its
// own lines. A blank first line would leave Q2 no title, so each edit
// fails.
func TestReplaceItemRefusesMalformedText(t *testing.T) {
	tests := []struct {
		name    string
		newText string
		wantErr string
	}{
		{
			name:    "whitespace-line",
			newText: "Flag name\n  \n  Pick: A",
			wantErr: "must start with two spaces",
		},
		{
			name:    "no-indent",
			newText: "Flag name\nPick: A",
			wantErr: "must start with two spaces",
		},
		{
			name:    "blank-title",
			newText: "\n  Pick: A",
			wantErr: "must not be blank",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			item, err := FindItem(questionCard, "DEMO-001", OpenQuestions, "Q2")
			if err != nil {
				t.Fatal(err)
			}

			got, err := ReplaceItem(questionCard, item, tt.newText)

			if err == nil {
				t.Fatalf("err = nil, want %q", tt.wantErr)
			}
			if !strings.Contains(err.Error(), tt.wantErr) {
				t.Fatalf("err = %v, want %q", err, tt.wantErr)
			}
			if got != "" {
				t.Errorf("card = %q, want no new card", got)
			}
		})
	}
}
