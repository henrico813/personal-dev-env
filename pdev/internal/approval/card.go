package approval

import (
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"slices"
)

// A high-risk card shows "!" before its queue position in the popup.
const (
	RiskNormal = "normal"
	RiskHigh   = "high"
)

// Phone is the tool's choice for the phone question. StartWaitingPrograms
// asks on the phone only for PhoneAsk.
const (
	PhoneAsk    = "ask"
	PhoneNotice = "notice"
	PhoneNone   = "none"
)

// Limits CheckCard applies.
const (
	maxFullBytes     = 1 << 20
	maxPreviewFields = 8
)

// What a screen draws for a request, filled in by the tool's adapter. Each
// screen adds who asked from the Record, and the popup adds the queue position
// from terminal.View.Queue.
type Card struct {
	Tool    string  `json:"tool"`    // Short label such as "Tracker"; GitHub's cards leave it empty.
	Action  string  `json:"action"`  // Such as "comment" or "create issue".
	Target  string  `json:"target"`  // Such as "#12"; empty for a create.
	Where   string  `json:"where"`   // Repository, project or file.
	Subject string  `json:"subject"` // Title, summary or a count such as "2 new lines".
	Preview Preview `json:"preview"`
	Full    string  `json:"full"`  // What the user approves; v and the terminal prompt show it.
	Risk    string  `json:"risk"`  // RiskNormal or RiskHigh.
	Phone   string  `json:"phone"` // PhoneAsk, PhoneNotice or PhoneNone.
	// JSON keys from a newer pdev that this build does not know. MarshalJSON
	// writes them back; no screen draws them.
	extra map[string]json.RawMessage
}

// What the popup shows below the subject.
type Preview struct {
	Fields [][2]string `json:"fields,omitempty"` // Name and value pairs, each drawn as one line.
	Text   string      `json:"text,omitempty"`   // Free text, such as an edit's changed lines and the body.
}

// The keys of Card's json tags; keep the two in step.
var cardKeys = []string{"tool", "action", "target", "where", "subject", "preview", "full", "risk", "phone"}

// The same fields without Card's JSON methods, so those methods can encode
// them without calling themselves.
type cardFields Card

// Writes the card's fields and the unknown keys UnmarshalJSON kept.
func (c Card) MarshalJSON() ([]byte, error) {
	data, err := json.Marshal(cardFields(c))
	if err != nil {
		return nil, err
	}
	if len(c.extra) == 0 {
		return data, nil
	}
	merged := maps.Clone(c.extra)
	if err := json.Unmarshal(data, &merged); err != nil {
		return nil, err
	}
	return json.Marshal(merged)
}

// Reads the card's fields and keeps every other key for MarshalJSON.
func (c *Card) UnmarshalJSON(data []byte) error {
	if err := json.Unmarshal(data, (*cardFields)(c)); err != nil {
		return err
	}
	var extra map[string]json.RawMessage
	if err := json.Unmarshal(data, &extra); err != nil {
		return err
	}
	for _, key := range cardKeys {
		delete(extra, key)
	}
	c.extra = nil
	if len(extra) > 0 {
		c.extra = extra
	}
	return nil
}

// Refuses an empty Full, an unknown Risk or Phone, more than 8 preview fields,
// or a Full over 1 MiB. It never refuses a long line, since screens clip.
func CheckCard(c Card) error {
	isKnownRisk := slices.Contains([]string{RiskNormal, RiskHigh}, c.Risk)
	isKnownPhone := slices.Contains([]string{PhoneAsk, PhoneNotice, PhoneNone}, c.Phone)
	switch {
	case c.Full == "":
		return errors.New("card has no full text to approve")
	case len(c.Full) > maxFullBytes:
		return fmt.Errorf("card full text is over %d bytes", maxFullBytes)
	case !isKnownRisk:
		return fmt.Errorf("card risk %q is not %q or %q", c.Risk, RiskNormal, RiskHigh)
	case !isKnownPhone:
		return fmt.Errorf(
			"card phone %q is not %q, %q or %q",
			c.Phone,
			PhoneAsk,
			PhoneNotice,
			PhoneNone,
		)
	case len(c.Preview.Fields) > maxPreviewFields:
		return fmt.Errorf(
			"card has %d preview fields, more than %d",
			len(c.Preview.Fields),
			maxPreviewFields,
		)
	}
	return nil
}
