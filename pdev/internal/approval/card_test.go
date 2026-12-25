package approval

import (
	"encoding/json"
	"strings"
	"testing"
)

// Screens draw any card they get, so CheckCard must reject a card with no
// full text, full text over 1 MiB, an unknown risk or phone policy, or too
// many preview fields.
func TestCheckCardRefusesBadCards(t *testing.T) {
	valid := Card{Action: "create issue", Full: "issue text", Risk: RiskNormal, Phone: PhoneAsk}
	if err := CheckCard(valid); err != nil {
		t.Fatalf("CheckCard(valid) = %v", err)
	}
	cases := []struct {
		name   string
		change func(*Card)
		want   string
	}{
		{
			name:   "empty full",
			change: func(c *Card) { c.Full = "" },
			want:   "no full text",
		},
		{
			name:   "full one byte over 1 MiB",
			change: func(c *Card) { c.Full = strings.Repeat("x", 1<<20+1) },
			want:   "over 1048576 bytes",
		},
		{
			name:   "unknown risk",
			change: func(c *Card) { c.Risk = "low" },
			want:   `risk "low"`,
		},
		{
			name:   "unknown phone",
			change: func(c *Card) { c.Phone = "maybe" },
			want:   `phone "maybe"`,
		},
		{
			name:   "nine preview fields",
			change: func(c *Card) { c.Preview.Fields = make([][2]string, 9) },
			want:   "9 preview fields",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			card := valid
			tc.change(&card)

			err := CheckCard(card)

			if err == nil {
				t.Fatalf("CheckCard() = nil, want an error with %q", tc.want)
			}
			if !strings.Contains(err.Error(), tc.want) {
				t.Errorf("CheckCard() = %v, want an error with %q", err, tc.want)
			}
		})
	}
}

// A card saved by a newer pdev may hold keys this build does not know.
// Loading and saving it again must keep them, or the newer pdev loses what
// its adapter filled in.
func TestCardKeepsUnknownFields(t *testing.T) {
	saved := `{"tool":"Demo","action":"add rules","full":"+ one line","risk":"normal","phone":"ask","badge":{"color":"red"}}`
	var card Card

	if err := json.Unmarshal([]byte(saved), &card); err != nil {
		t.Fatal(err)
	}
	card.Subject = "one line"
	again, err := json.Marshal(card)

	keepsBadge := strings.Contains(string(again), `"badge":{"color":"red"}`)
	hasSubject := strings.Contains(string(again), `"subject":"one line"`)
	if !keepsBadge || !hasSubject {
		t.Errorf("saved again as %s (%v), want the badge key and the new subject", again, err)
	}
}
