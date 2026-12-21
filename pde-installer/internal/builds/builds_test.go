package builds

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"

	"pde-installer/internal/fsutil"
	"pde-installer/internal/run"
	"pde-installer/internal/testfile"
)

// A blocked binary path is broken rather than missing.
func TestBuildProbeReturnsFilesystemErrors(t *testing.T) {
	t.Parallel()
	home := t.TempDir()
	blockingPath := filepath.Join(home, ".local", "bin")
	if err := os.MkdirAll(filepath.Dir(blockingPath), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(blockingPath, []byte("blocked"), 0o644); err != nil {
		t.Fatal(err)
	}
	_, err := New(home, t.TempDir(), run.Runner{}).Probe("planner")
	if err == nil {
		t.Fatal("Probe() error = nil")
	}
}

// Reconciliation must activate builds and preserve prior binaries. If a later
// install step fails, the installer rolls back, so the old files must return;
// on upgraded machines the old pde-gh-write and pde-pr-approve are the bash
// scripts chezmoi used to install. An unchanged rerun must not rebuild.
func TestReconcileBuildsAndRollsBack(t *testing.T) {
	home := t.TempDir()
	repoRoot := t.TempDir()
	writeBuildSources(t, repoRoot)
	// Fake go, cargo and python scripts write placeholder binaries and log each build.
	logPath := filepath.Join(t.TempDir(), "build.log")
	manager := newFixtureManager(t, home, repoRoot, logPath)

	// Includes plain-file tools that become links, and hub-next, a dropped
	// name, so the rollback also restores a deleted file.
	for _, name := range []string{
		"planner", "opencode-inline-shim", "vibe", "pde-gh-write", "pde-pr-approve", "gh", "glimmer", "hub-next",
		"skill-lessons", "hub", "prs", "pde-check-branch",
	} {
		writeBuildFile(t, filepath.Join(home, ".local", "bin", name), "old "+name+"\n", 0o755)
	}
	writeBuildFile(t, manager.statePath(), "old state\n", 0o644)

	journal, err := manager.Reconcile("full")
	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	assertBuildOutputs(t, home)
	for name, program := range map[string]string{
		"gh":               "pde-gh",
		"pde-gh-guard":     "pde-gh",
		"pde-gh-write":     "pde-gh",
		"pde-check-branch": "dev-helpers",
	} {
		alias, err := os.Readlink(filepath.Join(home, ".local", "bin", name))
		if err != nil {
			t.Fatalf("%s is not a symlink: %v", name, err)
		}
		if alias != filepath.Join(home, ".local", "bin", program) {
			t.Fatalf("%s -> %q, want %s", name, alias, program)
		}
	}
	assertBuildArtifactsRemoved(t, filepath.Join(home, ".local", "state", "pde", "build-stage"))
	// Roll back as a failed later install step would.
	if err := journal.RollBack(); err != nil {
		t.Fatalf("RollBack() error = %v", err)
	}
	for _, name := range []string{
		"planner", "opencode-inline-shim", "vibe", "pde-gh-write", "pde-pr-approve", "gh", "glimmer", "hub-next",
		"skill-lessons", "hub", "prs", "pde-check-branch",
	} {
		assertBuildFile(t, filepath.Join(home, ".local", "bin", name), "old "+name+"\n")
	}
	assertBuildFile(t, manager.statePath(), "old state\n")

	// Build and commit, then run again with nothing changed.
	journal, err = manager.Reconcile("full")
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
	journal, err = manager.Reconcile("full")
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
		t.Fatalf("unchanged Reconcile() rebuilt tools: before %q, after %q", before, after)
	}

	// A tool left out of the source hashes would never rebuild after a change.
	writeBuildFile(t, filepath.Join(repoRoot, "glimmer", "input.txt"), "changed\n", 0o644)
	journal, err = manager.Reconcile("full")
	if err != nil {
		t.Fatalf("changed Reconcile() error = %v", err)
	}
	if len(journal.Changes) == 0 {
		t.Fatal("changed Rust review source did not rebuild")
	}
}

// Agents ask for approval through pde-gh-write, a link to pde-gh, so an
// install must restore a lost link even when no source changed. Without
// that check every other installer test still passes.
func TestReconcileRestoresMissingWriteLink(t *testing.T) {
	home := t.TempDir()
	repoRoot := t.TempDir()
	writeBuildSources(t, repoRoot)
	logPath := filepath.Join(t.TempDir(), "build.log")
	manager := newFixtureManager(t, home, repoRoot, logPath)
	// A finished install, then only the link is deleted.
	journal, err := manager.Reconcile("full")
	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}
	link := filepath.Join(home, ".local", "bin", "pde-gh-write")
	if err := os.Remove(link); err != nil {
		t.Fatal(err)
	}

	journal, err = manager.Reconcile("full")

	if err != nil {
		t.Fatalf("second Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("second CommitJournals() error = %v", err)
	}
	target, err := os.Readlink(link)
	if err != nil {
		t.Fatalf("pde-gh-write is missing: %v", err)
	}
	if target != filepath.Join(home, ".local", "bin", "pde-gh") {
		t.Fatalf("pde-gh-write -> %q, want pde-gh", target)
	}
}

// A uv install leaves skill-lessons as a link into uv's tool folder. If the
// installer accepted the link, that machine would keep the old tool until
// some other build input changes.
func TestReconcileReplacesLinkedSkillLessons(t *testing.T) {
	manager, _, _ := newCommittedManager(t)
	tool := filepath.Join(manager.Home, ".local", "bin", "skill-lessons")
	uvCopy := filepath.Join(t.TempDir(), "skill-lessons")
	testfile.WriteExecutable(t, uvCopy, "#!/bin/sh\nexit 0\n# installed by uv\n")
	if err := os.Remove(tool); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(uvCopy, tool); err != nil {
		t.Fatal(err)
	}

	journal, err := manager.Reconcile("full")

	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}
	info, err := os.Lstat(tool)
	if err != nil {
		t.Fatal(err)
	}
	if !info.Mode().IsRegular() {
		t.Fatalf("skill-lessons mode = %s, want a regular file", info.Mode())
	}
	assertBuildFile(t, tool, "#!/bin/sh\nexit 0\n# built by python\n")
}

// Any input change rebuilds every tool, vibe's long Rust build included, so
// Python caches and test edits must not count. A missed source change would
// not reach the machine until some other build input changes.
func TestOnlyPythonInputsTriggerRebuild(t *testing.T) {
	tests := []struct {
		name, path string
		rebuild    bool
	}{
		{"source", "skill-lessons/src/skill_lessons/cli.py", true},
		{"build script", "skill-lessons/build.py", true},
		{"bytecode cache", "skill-lessons/src/skill_lessons/__pycache__/cli.cpython-310.pyc", false},
		{"test", "skill-lessons/tests/test_cli.py", false},
		{"card bytecode cache", "kanban/__pycache__/test_card.cpython-311.pyc", false},
		{"card test cache", "kanban/.pytest_cache/v/cache/lastfailed", false},
		{"card lint cache", "kanban/.ruff_cache/0.9.0/1234", false},
		{
			name:    "source in a subfolder",
			path:    "skill-lessons/src/skill_lessons/store/files.py",
			rebuild: true,
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			manager, repoRoot, logPath := newCommittedManager(t)
			before := readBuildLog(t, logPath)
			writeBuildFile(t, filepath.Join(repoRoot, tt.path), "changed\n", 0o644)

			journal, err := manager.Reconcile("full")
			if err != nil {
				t.Fatalf("Reconcile() error = %v", err)
			}
			if err := fsutil.CommitJournals(journal); err != nil {
				t.Fatalf("CommitJournals() error = %v", err)
			}

			if rebuilt := readBuildLog(t, logPath) != before; rebuilt != tt.rebuild {
				t.Fatalf("rebuilt = %v, want %v", rebuilt, tt.rebuild)
			}
		})
	}
}

// Card's build spec copies planner's, so its source path is easy to leave wrong.
// A wrong path leaves card stale after kanban edits until another input changes.
func TestCardSourceChangeTriggersRebuild(t *testing.T) {
	manager, repoRoot, logPath := newCommittedManager(t)
	before := readBuildLog(t, logPath)
	writeBuildFile(t, filepath.Join(repoRoot, "kanban", "main.go"), "changed\n", 0o644)

	journal, err := manager.Reconcile("full")

	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}
	if readBuildLog(t, logPath) == before {
		t.Fatal("a kanban source change did not rebuild card")
	}
}

// Card's spec repeats the kanban path in source and Dir, so one is easy to
// leave wrong. A wrong Dir builds another folder's package, so the install
// fails or puts another tool in card's place.
func TestCardBuildRunsInKanbanFolder(t *testing.T) {
	_, _, logPath := newCommittedManager(t)

	if log := readBuildLog(t, logPath); !strings.Contains(log, "go kanban\n") {
		t.Fatalf("build log = %q, want a go build run in kanban", log)
	}
}

// A build that succeeds but cannot run must not stay installed: the
// --version check fails, and every tool from the previous install comes back.
func TestBrokenSkillLessonsRevertsEveryTool(t *testing.T) {
	home, repoRoot := t.TempDir(), t.TempDir()
	writeBuildSources(t, repoRoot)
	manager := newFixtureManager(t, home, repoRoot, filepath.Join(t.TempDir(), "build.log"))
	testfile.WriteExecutable(t, manager.python, "#!/bin/sh\nprintf '%s\\n' '#!/bin/sh' 'exit 1' > \"$3\"\nchmod +x \"$3\"\n")
	names := []string{
		"planner", "opencode-inline-shim", "vibe", "pde-gh-write", "pde-pr-approve", "glimmer", "hub-next",
		"skill-lessons", "hub", "prs",
	}
	for _, name := range names {
		writeBuildFile(t, filepath.Join(home, ".local", "bin", name), "old "+name+"\n", 0o755)
	}

	_, err := manager.Reconcile("full")

	if err == nil || !strings.Contains(err.Error(), "verify skill-lessons") {
		t.Fatalf("Reconcile() error = %v, want the skill-lessons check to fail", err)
	}
	for _, name := range names {
		assertBuildFile(t, filepath.Join(home, ".local", "bin", name), "old "+name+"\n")
	}
}

// Full builds blink.cmp from the installer's pinned URL and checksum, and
// client downloads the same archive through chezmoi. Different pins would give
// the two profiles different blink.cmp releases.
func TestClientBlinkPinMatchesBuildPin(t *testing.T) {
	path := filepath.Join("..", "..", "..", "chezmoi", ".chezmoiexternal.toml.tmpl")
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}

	_, entry, found := strings.Cut(string(data), `[".config/nvim/pack/plugins/start/blink.cmp"]`)
	entry, _, _ = strings.Cut(entry, "\n\n")

	if !found {
		t.Fatal("externals have no blink.cmp entry")
	}
	for _, want := range []string{
		`url = "` + defaultBlinkURL + `"`,
		`checksum.sha256 = "` + defaultBlinkSHA256 + `"`,
	} {
		if !strings.Contains(entry, want) {
			t.Errorf("blink.cmp external lacks %s", want)
		}
	}
}

// A failed check of a built tool must put back every old tool. A broken
// glimmer stops Ctrl+b e opening, and a broken hub stops every hub command.
func TestFailedToolCheckRestoresEveryTool(t *testing.T) {
	tests := []struct {
		tool, source string
	}{
		{
			tool:   "glimmer",
			source: "glimmer",
		},
		{
			tool:   "hub",
			source: "hub-rs",
		},
	}
	for _, tt := range tests {
		t.Run(tt.tool, func(t *testing.T) {
			home, repoRoot := t.TempDir(), t.TempDir()
			writeBuildSources(t, repoRoot)
			manager := newFixtureManager(t, home, repoRoot, filepath.Join(t.TempDir(), "build.log"))
			writeBuildFile(t, filepath.Join(repoRoot, tt.source, "fail-help"), "fail\n", 0o644)
			names := []string{
				"planner", "opencode-inline-shim", "vibe", "pde-gh-write", "pde-pr-approve",
				"glimmer", "hub-next", "skill-lessons", "hub", "prs",
			}
			for _, name := range names {
				writeBuildFile(t, filepath.Join(home, ".local", "bin", name), "old "+name+"\n", 0o755)
			}
			writeBuildFile(t, manager.statePath(), "old state\n", 0o644)

			_, err := manager.Reconcile("full")

			if err == nil || !strings.Contains(err.Error(), "verify "+tt.tool) {
				t.Fatalf("Reconcile() error = %v, want the %s check to fail", err, tt.tool)
			}
			for _, name := range names {
				assertBuildFile(t, filepath.Join(home, ".local", "bin", name), "old "+name+"\n")
			}
			assertBuildFile(t, manager.statePath(), "old state\n")
			stage := filepath.Join(home, ".local", "state", "pde", "build-stage")
			if _, err := os.Stat(stage); !os.IsNotExist(err) {
				t.Fatalf("build stage remains after failure: %v", err)
			}
		})
	}
}

// A client laptop has no Go or Rust, so any build but skill-lessons and
// skill-fix, which only zip Python files, would fail every client install.
func TestClientBuildsOnlyPythonTools(t *testing.T) {
	home, repoRoot := t.TempDir(), t.TempDir()
	writeBuildSources(t, repoRoot)
	logPath := filepath.Join(t.TempDir(), "build.log")
	manager := newFixtureManager(t, home, repoRoot, logPath)

	journal, err := manager.Reconcile("client")

	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatal(err)
	}
	if got := readBuildLog(t, logPath); got != "python\npython\n" {
		t.Fatalf("build log = %q, want two python builds", got)
	}
}

// A hub-next left on a full machine keeps running an old Rust hub that no
// install updates.
func TestReconcileRemovesLeftoverHubNext(t *testing.T) {
	home, repoRoot := t.TempDir(), t.TempDir()
	writeBuildSources(t, repoRoot)
	manager := newFixtureManager(t, home, repoRoot, filepath.Join(t.TempDir(), "build.log"))
	hubNext := filepath.Join(home, ".local", "bin", "hub-next")
	writeBuildFile(t, hubNext, "old hub-next\n", 0o755)

	journal, err := manager.Reconcile("full")
	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}

	if _, err := os.Lstat(hubNext); !os.IsNotExist(err) {
		t.Fatalf("Lstat(hub-next) error = %v, want not exist", err)
	}
}

// A client laptop keeps the build state of its last install, and client no
// longer builds hub. A hub left behind would never be updated again.
func TestReconcileOnClientRemovesFullHub(t *testing.T) {
	manager, _, _ := newCommittedManager(t)
	hub := filepath.Join(manager.Home, ".local", "bin", "hub")

	journal, err := manager.Reconcile("client")
	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}

	if _, err := os.Lstat(hub); !os.IsNotExist(err) {
		t.Fatalf("Lstat(hub) error = %v, want not exist", err)
	}
}

// Returns a manager whose tools are built and committed, with its repository
// root and the log that each fake build appends to.
func newCommittedManager(t *testing.T) (manager Manager, repoRoot, logPath string) {
	t.Helper()
	home := t.TempDir()
	repoRoot = t.TempDir()
	writeBuildSources(t, repoRoot)
	logPath = filepath.Join(t.TempDir(), "build.log")
	manager = newFixtureManager(t, home, repoRoot, logPath)
	journal, err := manager.Reconcile("full")
	if err != nil {
		t.Fatalf("Reconcile() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}
	return manager, repoRoot, logPath
}

// Writes a small source tree for each build the fake tools run.
func writeBuildSources(t *testing.T, repoRoot string) {
	t.Helper()
	for _, source := range []string{
		"planner", "kanban", "nvim-plugins/opencode-inline.nvim", "vibe", "pdev", "glimmer", "hub-rs", "prs",
	} {
		writeBuildFile(t, filepath.Join(repoRoot, source, "input.txt"), source+" source\n", 0o644)
	}
	root := filepath.Join(repoRoot, "skill-lessons")
	writeBuildFile(t, filepath.Join(root, "build.py"), "build\n", 0o644)
	writeBuildFile(t, filepath.Join(root, "src", "skill_lessons", "cli.py"), "cli\n", 0o644)
	writeBuildFile(t, filepath.Join(root, "tests", "test_cli.py"), "tests\n", 0o644)
	fix := filepath.Join(repoRoot, "skill-fix")
	writeBuildFile(
		t,
		filepath.Join(fix, "build.py"),
		"build\n",
		0o644,
	)
	writeBuildFile(
		t,
		filepath.Join(fix, "src", "skill_fix", "cli.py"),
		"cli\n",
		0o644,
	)
}

func newFixtureManager(t *testing.T, home, repoRoot, logPath string) Manager {
	t.Helper()
	testfile.WriteExecutable(t, filepath.Join(home, ".local", "bin", "go"), makeGoFixture(logPath))
	testfile.WriteExecutable(t, filepath.Join(home, ".local", "bin", "cargo"), makeCargoFixture(logPath))
	python := filepath.Join(t.TempDir(), "python3")
	testfile.WriteExecutable(t, python, makePythonFixture(logPath))
	manager := New(home, repoRoot, run.Runner{})
	manager.python = python
	return manager
}

func readBuildLog(t *testing.T, logPath string) string {
	t.Helper()
	data, err := os.ReadFile(logPath)
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

// Called as "python3 -I build.py OUTPUT" from a Python tool's folder; other
// leading arguments or a folder without build.py fail the build.
func makePythonFixture(logPath string) string {
	return fmt.Sprintf(`#!/bin/sh
set -eu
[ "$1 $2" = "-I build.py" ] || { echo "unexpected arguments: $*" >&2; exit 2; }
[ -f build.py ] || { echo "build.py is not in $PWD" >&2; exit 2; }
printf '%%s\n' python >> %s
printf '%%s\n' '#!/bin/sh' 'exit 0' '# built by python' > "$3"
chmod +x "$3"
`, quoteForShell(logPath))
}

// Logs "go FOLDER" with the folder it runs in, and writes a fake binary
// at the -o path.
func makeGoFixture(logPath string) string {
	return fmt.Sprintf(`#!/bin/sh
set -eu
printf 'go %%s\n' "${PWD##*/}" >> %s
output=
while [ "$#" -gt 0 ]; do
  if [ "$1" = -o ]; then
    output=$2
    break
  fi
  shift
done
mkdir -p "$GOCACHE" "$GOMODCACHE/module"
printf '%%s\n' cache > "$GOCACHE/content"
printf '%%s\n' module > "$GOMODCACHE/module/content"
# Like Go, leave the module folder read-only unless GOFLAGS has -modcacherw.
case " ${GOFLAGS:-} " in
  *" -modcacherw "*) ;;
  *) chmod a-w "$GOMODCACHE/module" ;;
esac
mkdir -p "$(dirname "$output")"
printf '%%s\n' '#!/bin/sh' 'exit 0' '# built by go' > "$output"
chmod +x "$output"
`, quoteForShell(logPath))
}

// A broken plugin symlink is replaced and restored by rollback.
func TestInstallPluginReplacesBrokenSymlink(t *testing.T) {
	home := t.TempDir()
	repoRoot := t.TempDir()
	name := "fixture.nvim"
	source := filepath.Join(repoRoot, "nvim-plugins", name, "lua")
	writeBuildFile(t, filepath.Join(source, "fixture", "init.lua"), "return {}\n", 0o644)
	destination := filepath.Join(home, ".config", "nvim", "pack", "plugins", "start", name)
	if err := os.MkdirAll(filepath.Dir(destination), 0o755); err != nil {
		t.Fatal(err)
	}
	removedSource := filepath.Join(repoRoot, "removed")
	if err := os.Symlink(removedSource, destination); err != nil {
		t.Fatal(err)
	}

	journal, err := New(home, repoRoot, run.Runner{}).InstallPlugin(name)
	if err != nil {
		t.Fatalf("InstallPlugin() error = %v", err)
	}
	info, err := os.Lstat(destination)
	if err != nil {
		t.Fatal(err)
	}
	if !info.IsDir() {
		t.Fatalf("destination mode = %s, want directory", info.Mode())
	}
	assertBuildFile(t, filepath.Join(destination, "lua", "fixture", "init.lua"), "return {}\n")
	if err := journal.RollBack(); err != nil {
		t.Fatalf("RollBack() error = %v", err)
	}
	link, err := os.Readlink(destination)
	if err != nil {
		t.Fatal(err)
	}
	if link != removedSource {
		t.Fatalf("restored symlink = %q, want %q", link, removedSource)
	}
}

// An unchanged plugin installation produces no journal changes.
func TestInstallPluginSkipsUnchangedTree(t *testing.T) {
	home := t.TempDir()
	repoRoot := t.TempDir()
	name := "fixture.nvim"
	source := filepath.Join(repoRoot, "nvim-plugins", name, "lua")
	writeBuildFile(t, filepath.Join(source, "init.lua"), "return {}\n", 0o644)
	manager := New(home, repoRoot, run.Runner{})

	journal, err := manager.InstallPlugin(name)
	if err != nil {
		t.Fatalf("first InstallPlugin() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}
	journal, err = manager.InstallPlugin(name)
	if err != nil {
		t.Fatalf("second InstallPlugin() error = %v", err)
	}
	if len(journal.Changes) != 0 {
		t.Fatalf("unchanged InstallPlugin() changes = %d, want 0", len(journal.Changes))
	}
}

// The installed runtime remains after its source tree is removed.
func TestInstallPluginSurvivesSourceRemoval(t *testing.T) {
	home := t.TempDir()
	repoRoot := t.TempDir()
	name := "fixture.nvim"
	source := filepath.Join(repoRoot, "nvim-plugins", name, "lua")
	writeBuildFile(t, filepath.Join(source, "init.lua"), "return {}\n", 0o644)
	manager := New(home, repoRoot, run.Runner{})
	journal, err := manager.InstallPlugin(name)
	if err != nil {
		t.Fatalf("InstallPlugin() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}
	if err := os.RemoveAll(filepath.Join(repoRoot, "nvim-plugins")); err != nil {
		t.Fatal(err)
	}
	destination := filepath.Join(home, ".config", "nvim", "pack", "plugins", "start", name)
	assertBuildFile(t, filepath.Join(destination, "lua", "init.lua"), "return {}\n")
}

// The installed regent copy remains after the checkout is removed, so
// a running regent hub keeps its extension while the checkout changes.
func TestInstallRegentSurvivesCheckoutRemoval(t *testing.T) {
	home := t.TempDir()
	repoRoot := t.TempDir()
	writeBuildFile(t, filepath.Join(repoRoot, "regent", "index.ts"), "export default {}\n", 0o644)
	manager := New(home, repoRoot, run.Runner{})
	journal, err := manager.InstallRegent()
	if err != nil {
		t.Fatalf("InstallRegent() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}

	if err := os.RemoveAll(filepath.Join(repoRoot, "regent")); err != nil {
		t.Fatal(err)
	}

	assertBuildFile(t, filepath.Join(home, ".local", "share", "pde", "regent", "index.ts"), "export default {}\n")
}

// A second install from an unchanged checkout records no changes, so a
// routine install does not swap the copy under a running regent hub.
func TestInstallRegentSkipsUnchangedSource(t *testing.T) {
	home := t.TempDir()
	repoRoot := t.TempDir()
	writeBuildFile(t, filepath.Join(repoRoot, "regent", "index.ts"), "export default {}\n", 0o644)
	manager := New(home, repoRoot, run.Runner{})

	journal, err := manager.InstallRegent()
	if err != nil {
		t.Fatalf("first InstallRegent() error = %v", err)
	}
	if err := fsutil.CommitJournals(journal); err != nil {
		t.Fatalf("CommitJournals() error = %v", err)
	}
	journal, err = manager.InstallRegent()
	if err != nil {
		t.Fatalf("second InstallRegent() error = %v", err)
	}
	if len(journal.Changes) != 0 {
		t.Fatalf("unchanged InstallRegent() changes = %d, want 0", len(journal.Changes))
	}
}

// Invalid plugin names are rejected before source paths are used.
func TestInstallPluginRejectsInvalidName(t *testing.T) {
	for _, name := range []string{"", ".", "..", "nested/plugin.nvim"} {
		t.Run(name, func(t *testing.T) {
			_, err := New(t.TempDir(), t.TempDir(), run.Runner{}).InstallPlugin(name)
			if err == nil {
				t.Fatal("InstallPlugin() error = nil")
			}
		})
	}
}

func TestBlinkCleanupPreservesRollback(t *testing.T) {
	home := t.TempDir()
	repoRoot := t.TempDir()
	stateDir := filepath.Join(home, ".local", "state", "pde")
	destination := filepath.Join(home, ".config", "nvim", "pack", "plugins", "start", "blink.cmp")

	archive := makeBlinkArchiveFixture(t)
	digest := sha256.Sum256(archive)
	server := httptest.NewServer(http.HandlerFunc(func(response http.ResponseWriter, _ *http.Request) {
		_, _ = response.Write(archive)
	}))
	defer server.Close()

	testfile.WriteExecutable(t, filepath.Join(home, ".local", "bin", "cargo"), makeBlinkCargoFixture())
	testfile.WriteExecutable(t, filepath.Join(home, ".local", "bin", "nvim"), "#!/bin/sh\nexit 0\n")
	writeBuildFile(t, filepath.Join(destination, "old"), "old plugin\n", 0o644)

	manager := New(home, repoRoot, run.Runner{})
	manager.blinkURL = server.URL
	manager.blinkSHA256 = hex.EncodeToString(digest[:])

	journal, err := manager.BuildBlink()
	if err != nil {
		t.Fatalf("BuildBlink() error = %v", err)
	}

	assertBuildFile(t, filepath.Join(destination, "lib", "libblink_cmp_fuzzy.so"), "blink library\n")
	assertBlinkArtifactsRemoved(t, stateDir)

	if err := journal.RollBack(); err != nil {
		t.Fatalf("RollBack() error = %v", err)
	}
	assertBuildFile(t, filepath.Join(destination, "old"), "old plugin\n")
}

// Without mpvpaper-holder the Sway wallpaper does not start. A rollback must
// restore the old mpvpaper and remove the new holder.
func TestMpvpaperInstallsHolderAndRollsBack(t *testing.T) {
	home := t.TempDir()
	bin := filepath.Join(home, ".local", "bin")
	manager, _ := newPlayerManager(t, home)
	testfile.WriteExecutable(t, filepath.Join(bin, "mpvpaper"), "#!/bin/sh\nexit 0\n# old\n")

	journal, err := manager.BuildWallpaperPlayer("sway")
	if err != nil {
		t.Fatalf("BuildWallpaperPlayer() error = %v", err)
	}

	for _, name := range []string{"mpvpaper", "mpvpaper-holder"} {
		assertBuildFile(t, filepath.Join(bin, name), "#!/bin/sh\nexit 0\n# built by ninja\n")
	}
	if err := journal.RollBack(); err != nil {
		t.Fatalf("RollBack() error = %v", err)
	}
	assertBuildFile(t, filepath.Join(bin, "mpvpaper"), "#!/bin/sh\nexit 0\n# old\n")
	if _, err := os.Stat(filepath.Join(bin, "mpvpaper-holder")); !os.IsNotExist(err) {
		t.Fatalf("Stat(mpvpaper-holder) error = %v, want not exist", err)
	}
}

// An unchanged rerun skips the download. A failing mpvpaper -h, as after an
// apt update removes libmpv, rebuilds the player.
func TestMpvpaperRebuildsOnlyWhenCheckFails(t *testing.T) {
	home := t.TempDir()
	player := filepath.Join(home, ".local", "bin", "mpvpaper")
	manager, downloads := newPlayerManager(t, home)
	build := func() {
		t.Helper()
		journal, err := manager.BuildWallpaperPlayer("sway")
		if err != nil {
			t.Fatalf("BuildWallpaperPlayer() error = %v", err)
		}
		if err := fsutil.CommitJournals(journal); err != nil {
			t.Fatalf("CommitJournals() error = %v", err)
		}
	}

	build()
	build()
	if got := downloads.Load(); got != 1 {
		t.Fatalf("downloads after an unchanged rerun = %d, want 1", got)
	}
	// A player that no longer starts, as after an apt update removes its libmpv.
	testfile.WriteExecutable(t, player, "#!/bin/sh\nexit 1\n")
	build()

	if got := downloads.Load(); got != 2 {
		t.Fatalf("downloads after a failed check = %d, want 2", got)
	}
	assertBuildFile(t, player, "#!/bin/sh\nexit 0\n# built by ninja\n")
}

// Returns a manager that downloads mpvpaper from a local server and builds it
// with fake meson and ninja, and the server's download count.
func newPlayerManager(t *testing.T, home string) (Manager, *atomic.Int32) {
	t.Helper()
	// The fake build ignores the source, so any archive works.
	archive := makeBlinkArchiveFixture(t)
	digest := sha256.Sum256(archive)
	var downloads atomic.Int32
	server := httptest.NewServer(http.HandlerFunc(func(response http.ResponseWriter, _ *http.Request) {
		downloads.Add(1)
		_, _ = response.Write(archive)
	}))
	t.Cleanup(server.Close)
	tools := t.TempDir()
	testfile.WriteExecutable(t, filepath.Join(tools, "meson"), "#!/bin/sh\nmkdir -p build\n")
	testfile.WriteExecutable(t, filepath.Join(tools, "ninja"), `#!/bin/sh
set -eu
for name in mpvpaper mpvpaper-holder; do
  printf '%s\n' '#!/bin/sh' 'exit 0' '# built by ninja' > "build/$name"
  chmod +x "build/$name"
done
`)
	t.Setenv("PATH", tools+string(os.PathListSeparator)+os.Getenv("PATH"))
	player := wallpaperPlayers["mpvpaper"]
	player.url, player.sha256 = server.URL, hex.EncodeToString(digest[:])
	manager := New(home, t.TempDir(), run.Runner{})
	manager.players = map[string]wallpaperPlayer{"mpvpaper": player}
	return manager, &downloads
}

func makeCargoFixture(logPath string) string {
	return fmt.Sprintf(`#!/bin/sh
set -eu
[ "$1 $2 $3" = "build --locked --release" ] || exit 2
printf '%%s\n' cargo >> %s
target=
name=${PWD##*/}
while [ "$#" -gt 0 ]; do
  case "$1" in
    --target-dir) target=$2; shift 2 ;;
    --bin) name=$2; shift 2 ;;
    *) shift ;;
  esac
done
mkdir -p "$CARGO_HOME"
printf '%%s\n' cache > "$CARGO_HOME/content"
output=$target/release/$name
mkdir -p "$(dirname "$output")"
printf '%%s\n' '#!/bin/sh' 'exit 0' '# built by cargo' > "$output"
if [ -f fail-help ]; then
  printf '%%s\n' '#!/bin/sh' 'exit 1' > "$output"
fi
chmod +x "$output"
`, quoteForShell(logPath))
}

func quoteForShell(value string) string {
	return "'" + value + "'"
}

func writeBuildFile(t *testing.T, path, content string, mode os.FileMode) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), mode); err != nil {
		t.Fatal(err)
	}
}

// Checks that each full-profile tool in ~/.local/bin came from its fake build.
func assertBuildOutputs(t *testing.T, home string) {
	t.Helper()
	for name, tool := range map[string]string{
		"planner":              "go",
		"card":                 "go",
		"opencode-inline-shim": "go",
		"vibe":                 "cargo",
		"pde-gh":               "go",
		"pde-pr-approve":       "go",
		"request-approval":     "go",
		"glimmer":              "cargo",
		"hub":                  "cargo",
		"skill-lessons":        "python",
		"skill-fix":            "python",
		"prs":                  "go",
		"pde-x-watch":          "go",
		"dev-helpers":          "go",
	} {
		assertBuildFile(t, filepath.Join(home, ".local", "bin", name), "#!/bin/sh\nexit 0\n# built by "+tool+"\n")
	}
}

func assertBuildFile(t *testing.T, path, want string) {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != want {
		t.Fatalf("%s = %q, want %q", path, data, want)
	}
}

func assertBuildArtifactsRemoved(t *testing.T, stageRoot string) {
	t.Helper()
	for _, path := range []string{
		filepath.Join(stageRoot, "planner"),
		filepath.Join(stageRoot, "opencode-inline-shim"),
		filepath.Join(stageRoot, "vibe-target"),
		filepath.Join(stageRoot, "glimmer-target"),
		filepath.Join(stageRoot, "hub-target"),
		filepath.Join(stageRoot, "go-cache"),
		filepath.Join(stageRoot, "go-mod-cache"),
		filepath.Join(stageRoot, "cargo-home"),
	} {
		if _, err := os.Stat(path); !os.IsNotExist(err) {
			t.Fatalf("Stat(%q) error = %v, want not exist", path, err)
		}
	}
}

func assertBlinkArtifactsRemoved(t *testing.T, stateDir string) {
	t.Helper()
	entries, err := os.ReadDir(stateDir)
	if err != nil {
		t.Fatal(err)
	}
	for _, entry := range entries {
		if !entry.IsDir() || !strings.HasPrefix(entry.Name(), ".blink-") {
			continue
		}
		workspace := filepath.Join(stateDir, entry.Name())
		for _, name := range []string{"blink.tar.gz", "target", "cargo-home"} {
			if _, err := os.Stat(filepath.Join(workspace, name)); !os.IsNotExist(err) {
				t.Fatalf("Stat(%q) error = %v, want not exist", filepath.Join(workspace, name), err)
			}
		}
		return
	}
	t.Fatal("blink workspace not found")
}

func makeBlinkCargoFixture() string {
	return `#!/bin/sh
set -eu
target=
while [ "$#" -gt 0 ]; do
  if [ "$1" = --target-dir ]; then
    target=$2
    break
  fi
  shift
done
mkdir -p "$CARGO_HOME" "$target/release"
printf '%s\n' cache > "$CARGO_HOME/cache"
printf '%s\n' 'blink library' > "$target/release/libblink_cmp_fuzzy.so"
chmod +x "$target/release/libblink_cmp_fuzzy.so"
`
}

func makeBlinkArchiveFixture(t *testing.T) []byte {
	t.Helper()
	var compressed bytes.Buffer
	zipper := gzip.NewWriter(&compressed)
	archive := tar.NewWriter(zipper)
	content := []byte("return {}\n")
	header := &tar.Header{
		Name: "blink-fixture/lua/blink/cmp/init.lua",
		Mode: 0o644,
		Size: int64(len(content)),
	}
	if err := archive.WriteHeader(header); err != nil {
		t.Fatal(err)
	}
	if _, err := archive.Write(content); err != nil {
		t.Fatal(err)
	}
	if err := archive.Close(); err != nil {
		t.Fatal(err)
	}
	if err := zipper.Close(); err != nil {
		t.Fatal(err)
	}
	return compressed.Bytes()
}
