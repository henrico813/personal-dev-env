package installer

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"pde-installer/internal/run"
)

// Days a marked hub folder keeps its rules live without the user's yes.
const adoptMarkerDays = 14

// Writes rules-adopt-pending into each herdr-hub.* folder under
// ~/.local/state, unless an earlier install left its stamp, and returns
// true when it marked them.
// The caller writes the stamp with writeAdoptStamp once the install succeeds.
func markHubFoldersForAdopt(home string, runner run.Runner, now time.Time) (bool, error) {
	stamp := buildAdoptStampPath(home)
	if _, err := os.Stat(stamp); err == nil {
		return false, nil
	} else if !errors.Is(err, os.ErrNotExist) {
		return false, fmt.Errorf("check %s: %w", stamp, err)
	}
	if runner.DryRun {
		plan := fmt.Sprintf("mark each hub folder so its unapproved rules stay live for %d days", adoptMarkerDays)
		return false, runner.Plan(plan, nil)
	}
	state := filepath.Join(home, ".local", "state")
	entries, err := os.ReadDir(state)
	failed := err != nil
	isMissing := errors.Is(err, os.ErrNotExist)
	if failed && !isMissing {
		return false, fmt.Errorf("list %s: %w", state, err)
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
			return false, fmt.Errorf("write %s: %w", path, err)
		}
	}
	return true, nil
}

// Writes the stamp that stops later installs from marking hub folders.
func writeAdoptStamp(home string) error {
	stamp := buildAdoptStampPath(home)
	if err := os.MkdirAll(filepath.Dir(stamp), 0o755); err != nil {
		return fmt.Errorf("create %s: %w", filepath.Dir(stamp), err)
	}
	if err := os.WriteFile(stamp, nil, 0o644); err != nil {
		return fmt.Errorf("write %s: %w", stamp, err)
	}
	return nil
}

// Returns the path of the stamp that writeAdoptStamp writes.
func buildAdoptStampPath(home string) string {
	return filepath.Join(home, ".local", "state", "pde", "rules-adopt-marked")
}
