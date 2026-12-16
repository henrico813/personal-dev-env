package npm

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"pde-installer/internal/fsutil"
	"pde-installer/internal/manifest"
	"pde-installer/internal/run"
	"pde-installer/internal/testfile"
)

// npm must install the versions assigned by the manifest.
func TestNPMUsesManifestVersions(t *testing.T) {
	t.Parallel()
	for _, spec := range listPackages() {
		item, ok := manifest.Find(spec.Name, manifest.NPM)
		if !ok || spec.Version != item.Version {
			t.Errorf("package %q version = %q, want %q", spec.Name, spec.Version, item.Version)
		}
	}
}

// The checked-in lock must include every pinned dependency.
func TestNPMLockIncludesPinnedPackages(t *testing.T) {
	t.Parallel()
	repoRoot, err := filepath.Abs(filepath.Join("..", "..", ".."))
	if err != nil {
		t.Fatal(err)
	}
	if err := New(t.TempDir(), repoRoot, run.Runner{}).ValidateLock(); err != nil {
		t.Fatalf("ValidateLock() error = %v", err)
	}
}

func TestNPMRunsRebuildAfterCI(t *testing.T) {
	home := t.TempDir()
	repoRoot, err := filepath.Abs(filepath.Join("..", "..", ".."))
	if err != nil {
		t.Fatal(err)
	}
	logPath := filepath.Join(t.TempDir(), "npm.log")
	writeNPMFixture(t, filepath.Join(home, ".local", "bin", "npm"), logPath)
	manager := New(home, repoRoot, run.Runner{})

	if _, err := manager.Reconcile(); err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	assertNPMCommands(t, logPath, "ci --ignore-scripts --no-audit --no-fund\nrebuild --foreground-scripts --no-audit --no-fund\n")
}

// Reconciliation must activate exact packages and preserve prior installs.
func TestNPMCacheCleanupPreservesRollback(t *testing.T) {
	home := t.TempDir()
	repoRoot, err := filepath.Abs(filepath.Join("..", "..", ".."))
	if err != nil {
		t.Fatal(err)
	}
	logPath := filepath.Join(t.TempDir(), "npm.log")
	writeNPMFixture(t, filepath.Join(home, ".local", "bin", "npm"), logPath)
	manager := New(home, repoRoot, run.Runner{})

	root := manager.Root()
	writeNPMFile(t, filepath.Join(root, "previous"), "old root\n", 0o644)
	for _, spec := range listLaunchedPackages() {
		writeNPMFile(t, filepath.Join(home, ".local", "bin", spec.Binary), "old "+spec.Binary+"\n", 0o755)
	}

	journal, err := manager.Reconcile()
	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	assertNPMInstall(t, manager)
	assertNoNPMCache(t, home)
	if err := journal.RollBack(); err != nil {
		t.Fatalf("RollBack() error = %v", err)
	}
	assertNPMFile(t, filepath.Join(root, "previous"), "old root\n")
	for _, spec := range listLaunchedPackages() {
		assertNPMFile(t, filepath.Join(home, ".local", "bin", spec.Binary), "old "+spec.Binary+"\n")
	}

	journal, err = manager.Reconcile()
	if err != nil {
		t.Fatalf("second Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}
	before, err := os.ReadFile(logPath)
	if err != nil {
		t.Fatal(err)
	}
	journal, err = manager.Reconcile()
	if err != nil {
		t.Fatalf("unchanged Reconcile() error = %v", err)
	}
	if len(journal.Changes) != 0 {
		t.Fatalf("unchanged Reconcile() changes = %d, want 0", len(journal.Changes))
	}
	after, err := os.ReadFile(logPath)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(after, before) {
		t.Fatalf("unchanged Reconcile() reran npm: before %q, after %q", before, after)
	}
	writeNPMFile(t, filepath.Join(root, "package-lock.json"), "changed\n", 0o644)
	journal, err = manager.Reconcile()
	if err != nil {
		t.Fatalf("changed lock Reconcile() error = %v", err)
	}
	if len(journal.Changes) == 0 {
		t.Fatal("changed lock did not rerun npm")
	}
	if err := journal.RollBack(); err != nil {
		t.Fatalf("changed lock RollBack() error = %v", err)
	}
}

// Lists the pinned packages that have a command in ~/.local/bin.
func listLaunchedPackages() []packageSpec {
	var launched []packageSpec
	for _, spec := range listPackages() {
		if spec.Binary != "" {
			launched = append(launched, spec)
		}
	}
	return launched
}

func writeNPMFixture(t *testing.T, path, logPath string) {
	t.Helper()
	var script strings.Builder
	fmt.Fprintf(&script, "#!/bin/sh\nset -eu\nprintf '%%s\\n' \"$*\" >> %q\n", logPath)
	script.WriteString("mkdir -p \"$npm_config_cache\"\nprintf '%s\\n' cache > \"$npm_config_cache/content\"\n")
	script.WriteString("[ \"$1\" = ci ] || exit 0\nmkdir -p node_modules/.bin\n")
	for _, spec := range listPackages() {
		metadata := filepath.Join("node_modules", filepath.FromSlash(spec.Name), "package.json")
		binary := filepath.Join("node_modules", ".bin", spec.Binary)
		fmt.Fprintf(&script, "mkdir -p %q\nprintf '%%s\\n' '{\"version\":\"%s\"}' > %q\n", filepath.Dir(metadata), spec.Version, metadata)
		if spec.Binary == "" {
			continue
		}
		fmt.Fprintf(&script, "printf '%%s\\n' '#!/bin/sh' 'printf \"%%s\\\\n\" \"%s\"' > %q\nchmod +x %q\n", spec.Version, binary, binary)
	}
	testfile.WriteExecutable(t, path, script.String())
}

func assertNPMInstall(t *testing.T, manager Manager) {
	t.Helper()
	for _, spec := range listPackages() {
		version, err := manager.ReadVersion(spec.Name)
		if err != nil {
			t.Fatal(err)
		}
		if version != spec.Version {
			t.Errorf("ReadVersion(%q) = %q, want %q", spec.Name, version, spec.Version)
		}
		if spec.Binary == "" {
			continue
		}
		launcher := filepath.Join(manager.Home, ".local", "bin", spec.Binary)
		target, err := os.Readlink(launcher)
		if err != nil {
			t.Fatalf("Readlink(%q) error = %v", launcher, err)
		}
		wantTarget := filepath.Join(manager.Root(), "node_modules", ".bin", spec.Binary)
		if target != wantTarget {
			t.Errorf("launcher target = %q, want %q", target, wantTarget)
		}
		output, err := manager.Runner.Query("check fixture", run.Command{Name: launcher, Args: []string{"--version"}})
		if err != nil {
			t.Fatal(err)
		}
		if got := strings.TrimSpace(string(output)); got != spec.Version {
			t.Errorf("%s version = %q, want %q", spec.Binary, got, spec.Version)
		}
	}
}

func writeNPMFile(t *testing.T, path, content string, mode os.FileMode) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), mode); err != nil {
		t.Fatal(err)
	}
}

func assertNPMFile(t *testing.T, path, want string) {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != want {
		t.Fatalf("%s = %q, want %q", path, data, want)
	}
}

func assertNPMCommands(t *testing.T, logPath, want string) {
	t.Helper()
	got, err := os.ReadFile(logPath)
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != want {
		t.Fatalf("npm commands = %q, want %q", got, want)
	}
}

func assertNoNPMCache(t *testing.T, home string) {
	t.Helper()
	parent := filepath.Join(home, ".local", "share", "pde")
	entries, err := os.ReadDir(parent)
	if err != nil {
		t.Fatal(err)
	}
	for _, entry := range entries {
		if !entry.IsDir() || !strings.HasPrefix(entry.Name(), ".npm-") {
			continue
		}
		if _, err := os.Stat(filepath.Join(parent, entry.Name(), "cache")); !os.IsNotExist(err) {
			t.Fatalf("Stat(npm cache) error = %v, want not exist", err)
		}
		return
	}
	t.Fatal("npm workspace not found")
}
