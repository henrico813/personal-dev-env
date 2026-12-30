package cmd

import (
	"io"
	"os"
	"os/exec"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// Unsetting HERDR_ENV keeps go test from opening popups in your Herdr, and
// the no-op runnerStart keeps approvals from starting the test binary. A test that
// needs either sets up a fake, as TestHerdrPopupUsesSocketRequest does.
func TestMain(m *testing.M) {
	os.Unsetenv("HERDR_ENV")
	os.Unsetenv("OPENCODE_SESSION_ID")
	// startOwnRunner starts this binary again as the runner, which then runs
	// as pde-pr-approve does.
	if picksRunnerMode(os.Args) {
		os.Exit(Main(os.Args))
	}
	runnerStart = func(*approval.Record) {}
	os.Exit(runOutsideCheckout(m))
}

// Reports whether args are those of a runner, as approval.StartRunner passes
// them.
func picksRunnerMode(args []string) bool {
	return len(args) == 3 && args[1] == approval.RunnerFlag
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

// A request of tool "tracker" whose card shows no tool name. Its ID is
// approvaltest.MakeRecordID(name).
func buildTrackerRecord(name, state string) *approval.Record {
	return &approval.Record{
		Version: approval.RecordVersion,
		ID:      approvaltest.MakeRecordID(name),
		Tool:    "tracker",
		State:   state,
		Card: approval.Card{
			Action: "comment",
			Risk:   approval.RiskNormal,
			Phone:  approval.PhoneAsk,
		},
	}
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
