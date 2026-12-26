package approval

import "strings"

// Lines the popup shows, the context lines and then the preview fields and
// text.
func Summary(rec *Record) []string {
	c := rec.Card
	summary := ContextLines(rec)
	for _, field := range c.Preview.Fields {
		summary = append(summary, field[0]+": "+field[1])
	}
	if c.Preview.Text != "" {
		summary = append(summary, strings.Split(c.Preview.Text, "\n")...)
	}
	return summary
}

// Lines that say what is asked, where, and by whom, with the subject last. The
// popup and the phone question both start with these, so they cannot drift.
func ContextLines(rec *Record) []string {
	c := rec.Card
	what := strings.TrimSpace(c.Action + " " + c.Target)
	if c.Tool != "" {
		what = c.Tool + ": " + what
	}
	lines := []string{what}
	if c.Where != "" {
		lines = append(lines, c.Where)
	}
	session := strings.Trim(rec.Workspace+" / "+rec.SessionTitle, " /")
	if session == "" {
		session = rec.SessionID
	}
	if session != "" {
		lines = append(lines, session)
	}
	if c.Subject != "" {
		lines = append(lines, c.Subject)
	}
	return lines
}
