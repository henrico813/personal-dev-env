package approval

import (
	"fmt"
	"os"
	"slices"
	"strings"
	"time"
)

// Returns the pending, unexpired requests of every tool, oldest first.
// Dismissed requests are left out unless includeDismissed is true.
func ListQueue(includeDismissed bool) []Saved {
	entries, err := os.ReadDir(buildEnvelopeDir())
	if err != nil {
		return nil
	}
	var queue []Saved
	for _, entry := range entries {
		id, isRequest := strings.CutSuffix(entry.Name(), ".json")
		if !isRequest {
			continue
		}
		// A file that cannot be read, such as one a newer pdev saved, is
		// left out, so no screen answers it.
		s, err := LoadSavedRequest(id)
		if err != nil {
			continue
		}
		shared := s.SharedFields()
		isPending := shared.State == StatePending
		isUnexpired := time.Since(shared.Updated) <= Expiry
		isListed := includeDismissed || !shared.Dismissed
		if isPending && isUnexpired && isListed {
			queue = append(queue, s)
		}
	}
	// Updated moves forward when a request changes, so it cannot order the queue.
	slices.SortFunc(queue, func(a, b Saved) int { return a.SharedFields().Created.Compare(b.SharedFields().Created) })
	return queue
}

// Loads one request of any tool by its ID. A missing request gives an error
// that wraps os.ErrNotExist, and an envelope a newer pdev saved gives a
// *NewerVersion error.
func LoadSavedRequest(id string) (Saved, error) {
	env, err := loadExistingEnvelope(id)
	if err != nil {
		// Returning env here would give a non-nil Saved that holds a nil *Envelope.
		return nil, err
	}
	return env, nil
}

// Like LoadEnvelope, but a missing request is an os.ErrNotExist error.
func loadExistingEnvelope(id string) (*Envelope, error) {
	env, found, err := LoadEnvelope(id)
	if err != nil {
		return nil, err
	}
	if !found {
		return nil, fmt.Errorf("request %s: %w", id, os.ErrNotExist)
	}
	return env, nil
}
