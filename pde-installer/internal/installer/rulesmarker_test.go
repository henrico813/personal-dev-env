package installer

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"
	"time"

	"pde-installer/internal/run"
)

// Only folders from before the first successful install may keep rules
// without the user's yes. A marker in a later folder would let its hub
// follow hand-written rules.
func TestMarkerReachesOnlyOldHubFolders(t *testing.T) {
	home := t.TempDir()
	state := filepath.Join(home, ".local", "state")
	for _, name := range []string{"herdr-hub.app", "herdr-hub.demo", "app"} {
		if err := os.MkdirAll(filepath.Join(state, name), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	runner := run.Runner{Stdout: &bytes.Buffer{}}
	now := time.Date(2026, 12, 1, 9, 0, 0, 0, time.UTC)

	// The first install marks the hub folders that exist.
	marked, err := markHubFoldersForAdopt(home, runner, now)
	if err != nil {
		t.Fatalf("first install: %v", err)
	}
	if !marked {
		t.Error("first install returned false, want true")
	}
	// The install succeeded, so it leaves its stamp.
	if err := writeAdoptStamp(home); err != nil {
		t.Fatalf("stamp: %v", err)
	}
	// A hub folder made after that install must get no marker.
	if err := os.Mkdir(filepath.Join(state, "herdr-hub.later"), 0o755); err != nil {
		t.Fatal(err)
	}
	// The second install finds the stamp and marks nothing.
	marked, err = markHubFoldersForAdopt(home, runner, now.AddDate(0, 0, 1))
	if err != nil {
		t.Fatalf("second install: %v", err)
	}
	if marked {
		t.Error("second install returned true, want false")
	}

	for _, name := range []string{"herdr-hub.app", "herdr-hub.demo"} {
		if _, err := os.Stat(filepath.Join(state, name, "rules-adopt-pending")); err != nil {
			t.Errorf("%s has no marker: %v", name, err)
		}
	}
	for _, name := range []string{"herdr-hub.later", "app"} {
		if _, err := os.Stat(filepath.Join(state, name, "rules-adopt-pending")); !os.IsNotExist(err) {
			t.Errorf("%s got a marker, err = %v", name, err)
		}
	}
}

// The marker holds the last of the 14 days, in the JSON form that hub reads.
// A wrong date would cut that time short, and a wrong form would stop the
// hub rules command with an error.
func TestMarkerLastsFourteenDays(t *testing.T) {
	home := t.TempDir()
	folder := filepath.Join(home, ".local", "state", "herdr-hub.app")
	if err := os.MkdirAll(folder, 0o755); err != nil {
		t.Fatal(err)
	}
	runner := run.Runner{Stdout: &bytes.Buffer{}}
	now := time.Date(2026, 12, 1, 9, 0, 0, 0, time.UTC)

	if _, err := markHubFoldersForAdopt(home, runner, now); err != nil {
		t.Fatalf("install: %v", err)
	}

	marker, err := os.ReadFile(filepath.Join(folder, "rules-adopt-pending"))
	if err != nil {
		t.Fatalf("read marker: %v", err)
	}
	if got, want := string(marker), "{\"until\": \"2026-12-15\"}\n"; got != want {
		t.Errorf("marker = %q, want %q", got, want)
	}
}
