package ghtool

import (
	"fmt"
	"strconv"
	"strings"
	"unicode"

	"pdev/internal/approval"
)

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
