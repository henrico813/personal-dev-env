package approval

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

const EditHeader = "Changes from the current pull request\n"

func FieldDiff(name string, present bool, current, requested string) (string, error) {
	if !present {
		return "No changes (" + name + " not in this command)\n", nil
	}
	return unifiedDiff(current, requested)
}

// A diff error is returned instead of being reported as "No changes".
func unifiedDiff(current, requested string) (string, error) {
	dir, err := os.MkdirTemp("", "pde-review-")
	if err != nil {
		return "", err
	}
	defer os.RemoveAll(dir)
	currentPath := filepath.Join(dir, "current")
	requestedPath := filepath.Join(dir, "requested")
	if err := os.WriteFile(currentPath, []byte(current+"\n"), 0o600); err != nil {
		return "", err
	}
	if err := os.WriteFile(requestedPath, []byte(requested+"\n"), 0o600); err != nil {
		return "", err
	}
	cmd := exec.Command("diff", "-u", "--label", "current", currentPath, "--label", "requested", requestedPath)
	output, err := cmd.Output()
	var exitErr *exec.ExitError
	switch {
	case err == nil:
		return "No changes\n", nil
	case errors.As(err, &exitErr) && exitErr.ExitCode() == 1:
		return string(output), nil
	default:
		return "", fmt.Errorf("compare pull request values: %w", err)
	}
}

func RequestText(req Request, edit string) string {
	if edit != "" {
		edit += "\n"
	}
	return fmt.Sprintf("%sid: %s\ntime: %d\ncommand: %s\ntitle:\n%s\nbody:\n%s\n",
		edit, req.ID, time.Now().Unix(), req.Command, req.Title, req.Body)
}

// Builds the card of a GitHub request. A Record builds it each time it is
// drawn, and Write saves a copy in the request's envelope.
func BuildPRCard(rec Record) Card {
	// Every action has normal risk, merge too, so no GitHub popup shows "!".
	card := Card{Action: "PR approval", Full: rec.ApprovalText, Risk: RiskNormal, Phone: PhoneAsk}
	if len(rec.Args) > 1 {
		card.Action = rec.Args[1] + " PR"
		if target, _ := findTarget(rec.Args[1], rec.Args[2:]); target != "" {
			card.Action, card.Target = rec.Args[1], "#"+target
		}
	}
	if rec.Repo != "" {
		card.Where = rec.Repo
	} else if rec.Directory != "" {
		card.Where = "dir: " + filepath.Base(rec.Directory)
	}
	card.Subject = rec.Title
	if card.Subject == "" {
		card.Subject = rec.PRTitle
	}
	// The full approval text starts with ID, time, and command lines that
	// would fill the popup, so the preview holds only an edit's changes and
	// the body.
	var text []string
	if len(rec.Args) > 1 && rec.Args[1] == "edit" {
		text = editChanges(rec.ApprovalText)
	}
	if rec.Body != "" {
		text = append(text, strings.Split(rec.Body, "\n")...)
	}
	card.Preview.Text = strings.Join(text, "\n")
	return card
}

// Lines the popup shows, the context lines and then the preview fields and
// text.
func Summary(c Card, s Shared) []string {
	summary := ContextLines(c, s)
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
func ContextLines(c Card, s Shared) []string {
	what := strings.TrimSpace(c.Action + " " + c.Target)
	if c.Tool != "" {
		what = c.Tool + ": " + what
	}
	lines := []string{what}
	if c.Where != "" {
		lines = append(lines, c.Where)
	}
	session := strings.Trim(s.Workspace+" / "+s.SessionTitle, " /")
	if session == "" {
		session = s.SessionID
	}
	if session != "" {
		lines = append(lines, session)
	}
	if c.Subject != "" {
		lines = append(lines, c.Subject)
	}
	return lines
}

// editChanges returns the "-old" and "+new" lines of a pr edit. It stops at the
// blank line before the body, so Markdown bullets ("- item") in the body are
// not shown as removed lines.
func editChanges(approvalText string) []string {
	_, changes, found := strings.Cut(approvalText, EditHeader)
	if !found {
		return nil
	}
	changes, _, _ = strings.Cut(changes, "\n\n")
	var lines []string
	for _, line := range strings.Split(changes, "\n") {
		if (strings.HasPrefix(line, "+") && !strings.HasPrefix(line, "+++")) ||
			(strings.HasPrefix(line, "-") && !strings.HasPrefix(line, "---")) {
			lines = append(lines, line)
		}
	}
	return lines
}
