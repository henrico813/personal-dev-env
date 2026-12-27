package ghtool

import (
	"errors"
	"fmt"
	"strconv"
	"strings"
	"unicode"

	"pdev/internal/approval"
)

// Puts the pull request's number into a command that names a branch or no
// pull request, and reports whether it did. pde-gh-write calls it before it
// files the command, so the request ID and every later step hold the number.
func pinPullRequestNumber(gh string, req *Request) (pinned bool, err error) {
	if namesPullRequest(*req) {
		return false, nil
	}
	pr, err := viewPR(gh, req.Directory, req.Repo, req.Target, fetchTimeout)
	answered := err == nil
	hasNumber := pr.Number > 0
	if answered && !hasNumber {
		err = errors.New("gh pr view printed no number")
	}
	if err != nil {
		return false, &approval.Refusal{Reason: describeFailedLookup(req.Operation, req.Target, err)}
	}
	req.Target = strconv.Itoa(pr.Number)
	req.Args = replaceTarget(req.Args, req.Target)
	req.Command = commandText(req.Args)
	return true, nil
}

// Reports whether a command names its pull request by number, or is a create,
// which acts on none.
func namesPullRequest(req Request) bool {
	isCreate := req.Operation == "create"
	return isCreate || isPRNumber(req.Target)
}

// Refuses a filed command that names no pull request by number. Two such
// commands on two branches would share one request, and the card of the first
// would stand for both.
func checkTargetIsNumber(req Request) error {
	if namesPullRequest(req) {
		return nil
	}
	reason := fmt.Sprintf("the command gives no pull request number, so the approval could not name the pull request; give the number right after pr %s", req.Operation)
	return &approval.Refusal{Reason: reason}
}

// Returns why a command with no pull request number is refused, with gh's own
// reason on one line, and what the agent types instead.
func describeFailedLookup(operation, target string, lookup error) string {
	branch := "the checked-out branch"
	if target != "" {
		branch = "the branch " + target
	}
	return fmt.Sprintf("cannot find the pull request of %s (%s); give its number right after pr %s", branch, cutToPlainFirstLine(lookup.Error()), operation)
}

// How many characters of gh's reason a refusal holds, before reasonCutMark.
const maxReasonLength = 200

// What ends a reason that was cut at maxReasonLength characters.
const reasonCutMark = "..."

// Returns the first line of text that is not blank, with only its characters
// U+0020 to U+007E and cut at maxReasonLength of them. The text is gh's own
// error, and an escape sequence or a carriage return in it would redraw the
// line the agent reads.
func cutToPlainFirstLine(text string) string {
	first, _, _ := strings.Cut(strings.TrimSpace(text), "\n")
	plain := strings.TrimSpace(strings.Map(dropUnsafeRune, first))
	if len(plain) <= maxReasonLength {
		return plain
	}
	return plain[:maxReasonLength] + reasonCutMark
}

// Returns r when it is one of the characters U+0020 to U+007E, and -1, which
// strings.Map drops, for any other.
func dropUnsafeRune(r rune) rune {
	isControl := r < ' '
	isBeyondASCII := r > '~'
	if isControl || isBeyondASCII {
		return -1
	}
	return r
}

// Looks up the pull request of a merge for the stack check. It returns nil
// for another command and for a failed lookup, which the run checks again.
func viewMergeTarget(gh string, req Request) *mergePR {
	if req.Operation != "merge" {
		return nil
	}
	pr, err := viewPR(gh, req.Directory, req.Repo, req.Target, lookupTimeout)
	found := err == nil && pr.Number > 0
	if !found {
		return nil
	}
	return &pr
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

// Returns what the card lists after the target, which is each option as
// quoteOption writes it and then a note for each text the command empties.
func listCardWords(approved approvedCommand) []string {
	return append(quoteOptions(listShownOptions(approved.Args)), listEmptiedTexts(approved)...)
}

// Returns "empty title" and "empty body" for a command that sets that text to
// nothing. gh then clears the text, and no other line of the card shows it.
func listEmptiedTexts(approved approvedCommand) []string {
	req, err := parseFiledCommand(filedCommand{Args: approved.Args, Body: approved.Body})
	if err != nil {
		return nil
	}
	titleIsEmpty := req.Title == ""
	bodyIsEmpty := req.Body == ""
	var emptied []string
	if req.HasTitle && titleIsEmpty {
		emptied = append(emptied, "empty title")
	}
	if req.HasBody && bodyIsEmpty {
		emptied = append(emptied, "empty body")
	}
	return emptied
}

// Returns the rows that list a command's options below the title. It returns
// none when the popup's header surely shows them all on the first line.
func buildOptionRows(approved approvedCommand) []string {
	if len(approved.Args) < 2 {
		return nil
	}
	words := listCardWords(approved)
	action, target := describeCommand(approved.Args)
	firstLine := strings.Join(append([]string{action, target}, words...), " ")
	if len([]rune(firstLine)) <= headerRoom {
		return nil
	}
	labeled := append([]string{optionRowLabel}, words...)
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
func checkOptionsFit(approved approvedCommand) error {
	rows := buildOptionRows(approved)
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
