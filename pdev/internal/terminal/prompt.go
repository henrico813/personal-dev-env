package terminal

import (
	"bufio"
	"fmt"
	"io"
	"os"
	"strings"

	"pdev/internal/approval"
)

// Input typed before the question is discarded. EOF or a closed terminal is
// not an answer.
func AskYesNo(tty *os.File, s approval.Saved) (string, error) {
	if err := flushInput(tty); err != nil {
		return "", err
	}
	question := "Approve this request?"
	if s.Tool() == approval.GitHubTool {
		question = "Approve this pull request?"
	}
	fmt.Fprint(tty, question+" Type yes or no, then Enter: ")
	scanner := bufio.NewScanner(tty)
	for scanner.Scan() {
		choice := strings.ToLower(strings.TrimSpace(scanner.Text()))
		if choice == approval.ChoiceYes || choice == approval.ChoiceNo {
			return choice, nil
		}
		fmt.Fprint(tty, "Please type yes or no, then Enter: ")
	}
	if err := scanner.Err(); err != nil {
		return "", err
	}
	return "", io.EOF
}
