package approval

import (
	"errors"
	"fmt"
	"os"
	"slices"
	"strings"
	"time"
)

// Returns the pending, unexpired requests of every tool, oldest first.
// Dismissed requests are left out unless includeDismissed is true.
func Queue(includeDismissed bool) []Saved {
	var queue []Saved
	for _, dir := range []string{stateDir(), buildEnvelopeDir()} {
		entries, err := os.ReadDir(dir)
		if err != nil {
			continue
		}
		for _, entry := range entries {
			id, isRequest := strings.CutSuffix(entry.Name(), ".json")
			if !isRequest {
				continue
			}
			// A file that cannot be read, such as one a newer pdev saved, is
			// left out, so no screen answers it.
			s, err := LoadAny(id)
			if err != nil {
				continue
			}
			shared := s.Common()
			if shared.State == StatePending && time.Since(shared.Updated) <= Expiry && (includeDismissed || !shared.Dismissed) {
				queue = append(queue, s)
			}
		}
	}
	// Updated moves forward when a request changes, so it cannot order the queue.
	slices.SortFunc(queue, func(a, b Saved) int { return a.Common().Created.Compare(b.Common().Created) })
	return queue
}

// Loads request id from pde/pr-write/ or pde/approval/. A missing request is
// os.ErrNotExist, and an envelope a newer pdev saved is a *NewerVersion error.
func LoadAny(id string) (Saved, error) {
	rec, err := Load(id)
	if err == nil {
		return &rec, nil
	}
	if !errors.Is(err, os.ErrNotExist) {
		return nil, err
	}
	env, found, err := LoadEnvelope(id)
	if err != nil {
		return nil, err
	}
	if !found {
		return nil, fmt.Errorf("request %s: %w", id, os.ErrNotExist)
	}
	return env, nil
}

// Waits for the lock beside the request file LoadAny reads, and holds it
// until the returned file is closed. An envelope's lock is the one
// LoadOrCreateEnvelope takes.
func LockAny(id string) (*os.File, error) {
	_, recordErr := os.Stat(recordPath(id))
	_, envelopeErr := os.Stat(buildEnvelopePath(id))
	if errors.Is(recordErr, os.ErrNotExist) && envelopeErr == nil {
		return lockPath(buildEnvelopePath(id))
	}
	return Lock(id)
}
