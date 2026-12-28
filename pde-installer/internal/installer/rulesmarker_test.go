package installer

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"
	"time"

	"pde-installer/internal/fsutil"
	"pde-installer/internal/run"
)

// Only folders from before the first successful install may keep rules
// without the user's yes, and only for 14 days from it. An install that
// marked again would give a later folder a marker, or move an old
// folder's date on with each hourly update, so its rules stayed live.
func TestMarkerReachesOnlyOldHubFolders(t *testing.T) {
	home := t.TempDir()
	state := filepath.Join(home, ".local", "state")
	for _, name := range []string{"herdr-hub.app", "herdr-hub.demo", "app"} {
		if err := os.MkdirAll(filepath.Join(state, name), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	// A file with a hub folder's name gets no marker and must not stop the install.
	if err := os.WriteFile(filepath.Join(state, "herdr-hub.log"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	runner := run.Runner{Stdout: &bytes.Buffer{}}
	now := time.Date(2026, 12, 1, 9, 0, 0, 0, time.UTC)

	// The first install marks the hub folders that exist and succeeds.
	journal, err := markHubFoldersForAdopt(home, runner, now)
	if err != nil {
		t.Fatalf("first install: %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("commit first install: %v", err)
	}
	// A hub folder made after that install must get no marker.
	if err := os.Mkdir(filepath.Join(state, "herdr-hub.later"), 0o755); err != nil {
		t.Fatal(err)
	}
	// A day later, the second install must find the stamp and mark nothing.
	if _, err := markHubFoldersForAdopt(home, runner, now.AddDate(0, 0, 1)); err != nil {
		t.Fatalf("second install: %v", err)
	}

	firstInstallMarker := "{\"until\": \"2026-12-15\"}\n"
	for _, name := range []string{"herdr-hub.app", "herdr-hub.demo"} {
		marker, err := os.ReadFile(filepath.Join(state, name, "rules-adopt-pending"))
		if err != nil {
			t.Errorf("%s has no marker: %v", name, err)
			continue
		}
		if got := string(marker); got != firstInstallMarker {
			t.Errorf("%s marker = %q, want the first install's %q", name, got, firstInstallMarker)
		}
	}
	for _, name := range []string{"herdr-hub.later", "app"} {
		if _, err := os.Stat(filepath.Join(state, name, "rules-adopt-pending")); !os.IsNotExist(err) {
			t.Errorf("%s got a marker, err = %v", name, err)
		}
	}
}

// An install that fails after the marking must leave no stamp, so the
// next install marks the folders again. A stamp left behind would cut the
// 14 days short by the time between the failed install and the next one.
func TestMarkerDateRenewsAfterRollback(t *testing.T) {
	home := t.TempDir()
	folder := filepath.Join(home, ".local", "state", "herdr-hub.app")
	if err := os.MkdirAll(folder, 0o755); err != nil {
		t.Fatal(err)
	}
	runner := run.Runner{Stdout: &bytes.Buffer{}}
	now := time.Date(2026, 12, 1, 9, 0, 0, 0, time.UTC)

	// A later stage of the first install fails, so the install rolls back.
	journal, err := markHubFoldersForAdopt(home, runner, now)
	if err != nil {
		t.Fatalf("failed install: %v", err)
	}
	if err := journal.RollBack(); err != nil {
		t.Fatalf("roll back: %v", err)
	}
	// The next install runs a week later.
	if _, err := markHubFoldersForAdopt(home, runner, now.AddDate(0, 0, 7)); err != nil {
		t.Fatalf("next install: %v", err)
	}

	marker, err := os.ReadFile(filepath.Join(folder, "rules-adopt-pending"))
	if err != nil {
		t.Fatalf("read marker: %v", err)
	}
	if got, want := string(marker), "{\"until\": \"2026-12-22\"}\n"; got != want {
		t.Errorf("marker = %q, want %q", got, want)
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
