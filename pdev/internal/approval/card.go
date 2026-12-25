package approval

import (
	"errors"
	"fmt"
	"slices"
)

// A high-risk card shows "!" before its queue position in the popup.
const (
	RiskNormal = "normal"
	RiskHigh   = "high"
)

// Phone is the tool's choice for the phone question. StartMoshi does not read
// it and always asks.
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

// What a screen draws for a request, filled in by a tool's code. Each screen
// adds who asked from Shared, and the popup adds the queue position from
// terminal.View.Queue.
type Card struct {
	Tool    string // Short label such as "Tracker"; empty for GitHub.
	Action  string // Such as "comment" or "create issue".
	Target  string // Such as "#12"; empty for a create.
	Where   string // Repository, project or file.
	Subject string // Title, summary or a count such as "2 new lines".
	Preview Preview
	Full    string // What the user approves; v and the terminal prompt show it.
	Risk    string // RiskNormal or RiskHigh.
	Phone   string // PhoneAsk, PhoneNotice or PhoneNone.
}

// What the popup shows below the subject.
type Preview struct {
	Fields [][2]string // Name and value pairs, each drawn as one line.
	Text   string      // Free text, such as an edit's changed lines and the body.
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
