package ghtool

import (
	"fmt"
	"strconv"
	"strings"
	"unicode"

	"pdev/internal/approval"
)

// Finds the pull request a command acts on and saves its number as the
// command's target, so a later checkout cannot change which one runs. It
// returns the pull request when gh found it, for the stack check.
func pinPullRequest(gh string, req *Request) (*mergePR, error) {
	if req.Operation == "create" {
		return nil, nil
	}
	namesNumber := isPRNumber(req.Target)
	isMerge := req.Operation == "merge"
	if namesNumber && !isMerge {
		return nil, nil
	}
	limit := fetchTimeout
	if isMerge {
		// A merge also reads the stack from this answer, as it always has.
		limit = lookupTimeout
	}
	pr, err := viewPR(gh, req.Directory, req.Repo, req.Target, limit)
	found := err == nil && pr.Number > 0
	switch {
	case namesNumber && found:
		return &pr, nil
	case namesNumber:
		return nil, nil
	case !found:
		return nil, &approval.Refusal{Reason: describeMissingPR(req.Operation, req.Target)}
	}
	req.Target = strconv.Itoa(pr.Number)
	req.Args = replaceTarget(req.Args, pr.Number)
	req.Command = commandText(req.Args)
	return &pr, nil
}

// Returns why a command with no pull request number is refused, and what the
// agent types instead.
func describeMissingPR(operation, target string) string {
	branch := "the checked-out branch"
	if target != "" {
		branch = "the branch " + target
	}
	return fmt.Sprintf("cannot find the pull request of %s, so the approval could not name it; give its number right after pr %s", branch, operation)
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

// Returns the rows that list a command's options below the title. It returns
// none when the popup's header surely shows them all on the first line.
func buildOptionRows(args []string) []string {
	if len(args) < 2 {
		return nil
	}
	options := quoteOptions(listShownOptions(args))
	action, target := describeCommand(args)
	firstLine := strings.Join(append([]string{action, target}, options...), " ")
	if len([]rune(firstLine)) <= headerRoom {
		return nil
	}
	return wrapWords(append([]string{optionRowLabel}, options...), optionRowWidth)
}

// Refuses a command with more option rows than the popup's first screen
// holds, since the user would approve options that the screen did not show.
func checkOptionsFit(args []string) error {
	rows := len(buildOptionRows(args))
	if rows <= maxOptionRows {
		return nil
	}
	reason := fmt.Sprintf("has more options than the approval popup can show, since they need %d rows and %d fit; leave out options that repeat a default, or make the change with several commands", rows, maxOptionRows)
	return &approval.Refusal{Reason: reason}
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

// Returns each option as quoteOption writes it.
func quoteOptions(options []string) []string {
	quoted := make([]string, len(options))
	for index, option := range options {
		quoted[index] = quoteOption(option)
	}
	return quoted
}

// Returns option as the screens show it, quoted when it is empty or holds a
// space, a quote or a control character, so it cannot pass for two options.
func quoteOption(option string) string {
	needsQuoting := func(r rune) bool {
		return unicode.IsSpace(r) || unicode.IsControl(r) || r == '"' || !unicode.IsPrint(r)
	}
	isEmpty := option == ""
	hasUnsafeRune := strings.ContainsFunc(option, needsQuoting)
	if isEmpty || hasUnsafeRune {
		return strconv.Quote(option)
	}
	return option
}
