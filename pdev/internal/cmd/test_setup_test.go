package cmd

import (
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// Unsetting HERDR_ENV keeps go test from opening popups in your Herdr, and
// the no-op runnerStart keeps approvals from starting a runner. A test that
// needs either sets up a fake, as TestHerdrPopupUsesSocketRequest does.
func TestMain(m *testing.M) {
	runnerStart = func(*approval.Record) {}
	os.Unsetenv("HERDR_ENV")
	os.Unsetenv("OPENCODE_SESSION_ID")
	os.Exit(runOutsideCheckout(m))
}

// Tests run from a temp dir, outside this checkout, so its own ci/scan never
// checks test text. Returns the tests' exit code.
func runOutsideCheckout(m *testing.M) int {
	dir, err := os.MkdirTemp("", "pdev-cmd-test")
	if err != nil {
		panic(err)
	}
	defer os.RemoveAll(dir)
	if err := os.Chdir(dir); err != nil {
		panic(err)
	}
	return m.Run()
}

// A GitHub request saved with no command, so its card names no pull request.
func buildGitHubRecord(id, state string) *approval.Record {
	return &approval.Record{
		Version: approval.RecordVersion,
		ID:      id,
		Tool:    "github",
		State:   state,
		Card: approval.Card{
			Action: "PR approval",
			Risk:   approval.RiskNormal,
			Phone:  approval.PhoneAsk,
		},
	}
}

// A pending request of the demo tool, as a tool a registry file names saves it.
func buildDemoRecord(id string) *approval.Record {
	return &approval.Record{
		Version: approval.RecordVersion,
		ID:      id,
		Tool:    "demo",
		State:   approval.StatePending,
		Card: approval.Card{
			Tool:   "Demo tracker",
			Action: "comment",
			Target: "#12",
			Risk:   approval.RiskNormal,
			Phone:  approval.PhoneAsk,
		},
	}
}

// Writes the registry file that names the demo tool's adapter, in a config
// folder of this test alone.
func registerDemoTool(t *testing.T) {
	t.Helper()
	dir := filepath.Join(t.TempDir(), "pde", "approval-adapters.d")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	entry := `{"tool": "demo", "program": "/srv/project/bin/demo-adapter"}`
	if err := os.WriteFile(filepath.Join(dir, "demo.json"), []byte(entry), 0o600); err != nil {
		t.Fatal(err)
	}
	t.Setenv("XDG_CONFIG_HOME", filepath.Dir(filepath.Dir(dir)))
}

// discardStderr hides this program's messages for one test.
func discardStderr(t *testing.T) {
	t.Helper()
	approvaltest.Replace[io.Writer](t, &stderr, &strings.Builder{})
}

// A fixed large PID can belong to a live process. A child that has exited and
// been waited for has a free PID, unless the kernel has already reused it.
func deadPID(t *testing.T) int {
	t.Helper()
	cmd := exec.Command("true")
	if err := cmd.Run(); err != nil {
		t.Fatal(err)
	}
	return cmd.Process.Pid
}
