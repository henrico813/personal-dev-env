package installer

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"pde-installer/internal/fsutil"
	"pde-installer/internal/run"
)

// Days a marked hub folder keeps its rules live without the user's yes.
const adoptMarkerDays = 14

// Writes rules-adopt-pending into each herdr-hub.* folder under
// ~/.local/state, then the stamp that stops later installs from marking.
// The returned journal removes only the stamp on rollback, so the next
// install after a failed one marks the folders again.
func markHubFoldersForAdopt(home string, runner run.Runner, now time.Time) (*fsutil.Journal, error) {
	stamp := buildAdoptStampPath(home)
	if _, err := os.Stat(stamp); err == nil {
		return &fsutil.Journal{}, nil
	} else if !errors.Is(err, os.ErrNotExist) {
		return nil, fmt.Errorf("check %s: %w", stamp, err)
	}
	if runner.DryRun {
		plan := fmt.Sprintf("mark each hub folder so its unapproved rules stay live for %d days", adoptMarkerDays)
		return &fsutil.Journal{}, runner.Plan(plan, nil)
	}
	state := filepath.Join(home, ".local", "state")
	entries, err := os.ReadDir(state)
	failed := err != nil
	isMissing := errors.Is(err, os.ErrNotExist)
	if failed && !isMissing {
		return nil, fmt.Errorf("list %s: %w", state, err)
	}
	until := now.AddDate(0, 0, adoptMarkerDays).Format(time.DateOnly)
	marker := fmt.Sprintf("{\"until\": %q}\n", until)
	for _, entry := range entries {
		isDir := entry.IsDir()
		hasHubPrefix := strings.HasPrefix(entry.Name(), "herdr-hub.")
		if !isDir || !hasHubPrefix {
			continue
		}
		path := filepath.Join(state, entry.Name(), "rules-adopt-pending")
		if err := os.WriteFile(path, []byte(marker), 0o644); err != nil {
			return nil, fmt.Errorf("write %s: %w", path, err)
		}
	}
	return writeAdoptStamp(home, stamp)
}

// Writes the empty stamp file and returns the journal that records it.
func writeAdoptStamp(home, stamp string) (*fsutil.Journal, error) {
	if err := os.MkdirAll(filepath.Dir(stamp), 0o755); err != nil {
		return nil, fmt.Errorf("create %s: %w", filepath.Dir(stamp), err)
	}
	journal, err := fsutil.NewJournal(fsutil.JournalConfig{Home: home})
	if err != nil {
		return nil, err
	}
	// Recorded before the write, so recovery after a crash removes a stamp
	// that the write left behind.
	if err := journal.RecordCreated(stamp); err != nil {
		return nil, err
	}
	if err := os.WriteFile(stamp, nil, 0o644); err != nil {
		return nil, journal.Revert(fmt.Errorf("write %s: %w", stamp, err))
	}
	return journal, nil
}

// Returns the path of the stamp that markHubFoldersForAdopt writes.
func buildAdoptStampPath(home string) string {
	return filepath.Join(home, ".local", "state", "pde", "rules-adopt-marked")
}
