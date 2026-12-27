package ghtool

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"
	"unicode"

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

// What the first option row starts with, so the user can tell the rows from
// the text of a body.
const optionRowLabel = "options:"

// How many characters one option row holds, the width of a phone card. Herdr's
// popup is at least that wide.
const optionRowWidth = 37

// How many characters of the first line the popup's header shows for sure.
// The queue position, up to "99 of 99", takes the rest of the row.
const headerRoom = optionRowWidth - len("99 of 99") - 1

// How many option rows the popup's first screen has room for, below the
// repository, the session and the title.
const maxOptionRows = 3

// Returns the words of the card's first line for a saved command, such as
// "merge" and "#12", or "create PR" and "" for a command with no target.
func describeCommand(args []string) (action, target string) {
	if len(args) < 2 {
		return "PR approval", ""
	}
	if target, _ := FindCommandTarget(args); target != "" {
		return args[1], "#" + target
	}
	return args[1] + " PR", ""
}

// Returns what the card lists after the target, the quoted options and then
// "empty title" or "empty body". gh clears a text that the command sets to
// nothing, and no other line of the card shows it.
func listOptionsAndEmptiedTexts(req Request) []string {
	var listed []string
	for _, option := range listShownOptions(req.Args) {
		listed = append(listed, quoteOption(option))
	}
	titleIsEmpty := req.Title == ""
	bodyIsEmpty := req.Body == ""
	if req.HasTitle && titleIsEmpty {
		listed = append(listed, "empty title")
	}
	if req.HasBody && bodyIsEmpty {
		listed = append(listed, "empty body")
	}
	return listed
}

// Returns the rows that list a command's options below the title, where
// listed is what listOptionsAndEmptiedTexts returns. It returns none when the
// popup's header surely shows them all on the first line.
func buildOptionRows(args, listed []string) []string {
	action, target := describeCommand(args)
	firstLine := strings.Join(append([]string{action, target}, listed...), " ")
	if len([]rune(firstLine)) <= headerRoom {
		return nil
	}
	labeled := append([]string{optionRowLabel}, listed...)
	rows := wrapWords(labeled, optionRowWidth)
	if len(rows) > maxOptionRows {
		// Rows broken between words leave room unused, and a full row may
		// make the options fit.
		rows = fillRows(strings.Join(labeled, " "), optionRowWidth)
	}
	return rows
}

// Refuses a command with more option rows than the popup's first screen
// holds, since the user would approve options that the screen did not show.
func checkOptionsFit(args, listed []string) error {
	rows := buildOptionRows(args, listed)
	if len(rows) <= maxOptionRows {
		return nil
	}
	needed := len([]rune(strings.Join(rows, ""))) - len(optionRowLabel) - 1
	room := maxOptionRows*optionRowWidth - len(optionRowLabel) - 1
	reason := fmt.Sprintf("the command has more options than the approval popup can show, since they take %d characters and %d fit; leave out options that repeat a default, or make the change with several commands", needed, room)
	return &approval.Refusal{Reason: reason}
}

// Cuts text into rows of width characters each, with the rest in the last.
func fillRows(text string, width int) []string {
	var rows []string
	for rest := []rune(text); len(rest) > 0; {
		cut := min(width, len(rest))
		rows, rest = append(rows, string(rest[:cut])), rest[cut:]
	}
	return rows
}

// Joins words into rows of at most width characters and breaks between words
// where it can. A word longer than a whole row fills each row it crosses.
func wrapWords(words []string, width int) []string {
	var rows []string
	var row []rune
	for _, word := range words {
		rest := []rune(word)
		for len(rest) > 0 {
			room := width - len(row)
			if len(row) > 0 {
				// One column goes to the space before the word.
				room--
			}
			fitsRow := len(rest) <= room
			fitsNextRow := len(rest) <= width
			rowIsFull := room < 1
			switch {
			case fitsRow:
				row, rest = joinWord(row, rest), nil
			case fitsNextRow || rowIsFull:
				rows, row = append(rows, string(row)), nil
			default:
				rows, row, rest = append(rows, string(joinWord(row, rest[:room]))), nil, rest[room:]
			}
		}
	}
	if len(row) > 0 {
		rows = append(rows, string(row))
	}
	return rows
}

// Returns row with word added after a space, or word alone for an empty row.
func joinWord(row, word []rune) []rune {
	if len(row) == 0 {
		return word
	}
	return append(append(row, ' '), word...)
}

// Returns option as the screens show it, quoted when it is empty or holds a
// space, a quote or a control character, so it cannot pass for two options.
func quoteOption(option string) string {
	needsQuoting := func(r rune) bool { return r == ' ' || r == '"' || !unicode.IsPrint(r) }
	isEmpty := option == ""
	hasUnsafeRune := strings.ContainsFunc(option, needsQuoting)
	if isEmpty || hasUnsafeRune {
		return strconv.Quote(option)
	}
	return option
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
