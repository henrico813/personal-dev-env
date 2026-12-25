package card

import (
	"crypto/sha256"
	"encoding/hex"
	"strings"
)

// Lists the card keys in the depends_on field as the card writes them, or
// an empty list when the card has no such field.
func (c Card) ReadDependsOn() []string {
	return ReadFields(c.Text)["depends_on"].AsList()
}

// Returns the words of the first Acceptance Criteria checkbox that has
// words, ticked or not, and false when none has. It is the checkbox card
// move asks for before a move from draft to todo.
func (c Card) FindFirstCriterion() (string, bool) {
	criteria, _ := ReadSection(c.Text, Criteria)
	match := checkboxPattern.FindStringSubmatch(criteria)
	if match == nil {
		return "", false
	}
	return strings.TrimSpace(match[1]), true
}

// Returns the lower-case hex SHA-256 of the Context and Acceptance Criteria
// text, each under its heading and trimmed as card show --json prints it.
// The headings make a line moved from one section to the other change it.
func (c Card) HashCriteria() string {
	context, _ := ReadSection(c.Text, "Context")
	criteria, _ := ReadSection(c.Text, Criteria)
	hashed := "## Context\n" + strings.TrimSpace(context) + "\n## " + Criteria + "\n" + strings.TrimSpace(criteria) + "\n"
	sum := sha256.Sum256([]byte(hashed))
	return hex.EncodeToString(sum[:])
}
