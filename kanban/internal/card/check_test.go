package card

import (
	"slices"
	"strings"
	"testing"
)

// Two cards that depend on the same third card are not a loop. A false loop
// would fail card check on cards that have no fault.
func TestCheckDependsOnAllowsSharedDependency(t *testing.T) {
	cards := []Card{
		makeCardDependingOn("DEMO-1", "DEMO-2", "DEMO-3"),
		makeCardDependingOn("DEMO-2", "DEMO-4"),
		makeCardDependingOn("DEMO-3", "DEMO-4"),
		makeCardDependingOn("DEMO-4"),
	}

	problems := CheckDependsOn(cards)

	if len(problems) != 0 {
		t.Errorf("CheckDependsOn() = %v, want no problems", problems)
	}
}

// A card that depends on a loop without being on it gets no problem, and
// the walk from it ends. A walk that never ends stops card check for every
// card.
func TestCheckDependsOnPassesLoopDependant(t *testing.T) {
	cards := []Card{
		makeCardDependingOn("DEMO-1", "DEMO-2"),
		makeCardDependingOn("DEMO-2", "DEMO-3"),
		makeCardDependingOn("DEMO-3", "DEMO-2"),
	}

	problems := CheckDependsOn(cards)

	reported := []string{}
	for _, problem := range problems {
		reported = append(reported, problem.CardKey)
	}
	want := []string{"DEMO-2", "DEMO-3"}
	if !slices.Equal(reported, want) {
		t.Errorf("CheckDependsOn() reports %v, want %v", reported, want)
	}
}

// A card with this key whose frontmatter holds only depends_on.
func makeCardDependingOn(cardKey string, keys ...string) Card {
	return Card{
		CardKey: cardKey,
		Text:    "---\ndepends_on: [" + strings.Join(keys, ", ") + "]\n---\n",
	}
}
