package ghtool

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"pdev/internal/approval"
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

// Builds the card that is saved with a GitHub request and drawn on every
// screen, where listed is what listOptionsAndEmptiedTexts returns. Every
// action has normal risk, merge too, so no GitHub popup shows "!".
func buildPRCard(approved approvedCommand, listed []string) approval.Card {
	card := approval.Card{
		Full:  approved.ApprovalText,
		Risk:  approval.RiskNormal,
		Phone: approval.PhoneAsk,
	}
	card.Action, card.Target = describeCommand(approved.Args)
	isEdit := false
	var text []string
	if len(approved.Args) > 1 {
		isEdit = approved.Args[1] == "edit"
		// The phone shows the first line whole, so the options follow the
		// target there. The popup cuts it short, so long ones get rows too.
		card.Target = strings.TrimSpace(card.Target + " " + strings.Join(listed, " "))
		text = buildOptionRows(approved.Args, listed)
	}
	if approved.Repo != "" {
		card.Where = approved.Repo
	} else if approved.Directory != "" {
		card.Where = "dir: " + filepath.Base(approved.Directory)
	}
	card.Subject = approved.Title
	if card.Subject == "" {
		card.Subject = approved.PRTitle
	}
	// The full approval text starts with ID, time, and command lines that
	// would fill the popup, so the preview holds only the option rows, an
	// edit's changes and the body.
	if isEdit {
		text = append(text, editChanges(approved.ApprovalText)...)
	}
	if approved.Body != "" {
		text = append(text, strings.Split(approved.Body, "\n")...)
	}
	card.Preview.Text = strings.Join(text, "\n")
	return card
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
