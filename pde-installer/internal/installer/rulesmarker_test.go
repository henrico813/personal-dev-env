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
// without the user's yes, for 14 days. A marker in a later folder would let
// its hub follow hand-written rules.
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

	marked, err := markHubFoldersForAdopt(home, runner, now)
	if err != nil {
		t.Fatalf("first install: %v", err)
	}
	if !marked {
		t.Error("first install returned false, want true")
	}
	if err := writeAdoptStamp(home); err != nil {
		t.Fatalf("stamp: %v", err)
	}
	if err := os.Mkdir(filepath.Join(state, "herdr-hub.later"), 0o755); err != nil {
		t.Fatal(err)
	}
	marked, err = markHubFoldersForAdopt(home, runner, now.AddDate(0, 0, 1))
	if err != nil {
		t.Fatalf("second install: %v", err)
	}
	if marked {
		t.Error("second install returned true, want false")
	}

	for _, name := range []string{"herdr-hub.app", "herdr-hub.demo"} {
		marker, err := os.ReadFile(filepath.Join(state, name, "rules-adopt-pending"))
		if err != nil {
			t.Fatalf("%s has no marker: %v", name, err)
		}
		if got, want := string(marker), "{\"until\": \"2026-12-15\"}\n"; got != want {
			t.Errorf("%s marker = %q, want %q", name, got, want)
		}
	}
	for _, name := range []string{"herdr-hub.later", "app"} {
		if _, err := os.Stat(filepath.Join(state, name, "rules-adopt-pending")); !os.IsNotExist(err) {
			t.Errorf("%s got a marker, err = %v", name, err)
		}
	}
}
