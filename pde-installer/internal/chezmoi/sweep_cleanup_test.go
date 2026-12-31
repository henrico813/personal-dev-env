package chezmoi

import (
	"os"
	"os/exec"
	"path/filepath"
	"testing"

	"pde-installer/internal/testfile"
)

const sweepCleanupScript = "run_once_before_remove_sweep_timer.sh"

// The timer keeps firing after its unit files are gone unless the script
// disables it while systemd can still read them.
func TestSweepCleanupDisablesTimer(t *testing.T) {
	home := t.TempDir()
	binDir := filepath.Join(home, ".local", "bin")
	testfile.WriteExecutable(t, filepath.Join(binDir, "systemctl"), makeFakeSystemctlScript("0", ""))
	writeUserUnitFile(t, home, "pde-sweep.timer")

	output, err := runSweepCleanup(t, home, binDir+":"+os.Getenv("PATH"))

	if err != nil {
		t.Fatalf("cleanup failed: %v\n%s", err, output)
	}
	calls := readSystemctlCalls(t, home)
	assertSystemctlCallCount(t, calls, "--user disable --now pde-sweep.timer", 1)
}

// Docker smoke tests run no systemd user manager, so the script must still
// exit 0 there, or the whole install fails.
func TestSweepCleanupSucceedsWithoutUserManager(t *testing.T) {
	home := t.TempDir()
	binDir := filepath.Join(home, ".local", "bin")
	testfile.WriteExecutable(t, filepath.Join(binDir, "systemctl"), makeFakeSystemctlScript("1", ""))
	writeUserUnitFile(t, home, "pde-sweep.timer")
	link := writeWantsSymlink(t, home, "timers.target.wants", "pde-sweep.timer")

	output, err := runSweepCleanup(t, home, binDir+":"+os.Getenv("PATH"))

	if err != nil {
		t.Fatalf("cleanup failed without a user manager: %v\n%s", err, output)
	}
	assertPathRemoved(t, link)
}

// A PC where an earlier run deleted the timer file but not its link must still
// lose the link, or systemd keeps a link that points at nothing.
func TestSweepCleanupRemovesLinkWhenTimerFileIsGone(t *testing.T) {
	home := t.TempDir()
	link := writeWantsSymlink(t, home, "timers.target.wants", "pde-sweep.timer")

	output, err := runSweepCleanup(t, home, os.Getenv("PATH"))

	if err != nil {
		t.Fatalf("cleanup failed: %v\n%s", err, output)
	}
	assertPathRemoved(t, link)
}

// Runs the cleanup script with HOME and PATH set, and returns its output.
func runSweepCleanup(t *testing.T, home, pathValue string) ([]byte, error) {
	t.Helper()
	script := filepath.Join(findRepoRoot(t), "chezmoi", sweepCleanupScript)
	command := exec.Command("/bin/sh", script)
	command.Env = append(os.Environ(), "HOME="+home, "PATH="+pathValue)
	return command.CombinedOutput()
}
