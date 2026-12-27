package ghtool

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// Environment variables that carry a test's shortened value to the adapter
// program, which is this test binary started again. Only test code reads them.
const (
	mergePollEnv   = "PDEV_TEST_MERGE_POLL"
	cardTimeoutEnv = "PDEV_TEST_CARD_TIMEOUT"
	cardProgramEnv = "PDEV_TEST_CARD_PROGRAM"
)

// The empty approveProgram keeps go test from reaching your Herdr or phone
// through pde-pr-approve, and the no-op runnerStart from starting a runner. A
// test that needs either sets up a fake itself.
func TestMain(m *testing.M) {
	startedAsAdapter := picksAdapterMode(os.Args)
	// The registry file below names this binary, so pdev starts it as the
	// adapter program of "github".
	if startedAsAdapter {
		applyTestValues()
		os.Exit(Main(os.Args))
	}
	runnerStart = func(*approval.Record) {}
	approveProgram = func() string { return "" }
	os.Unsetenv("HERDR_ENV")
	os.Unsetenv("OPENCODE_SESSION_ID")
	os.Exit(runOutsideCheckout(m))
}

// Tests run from a temp dir, outside this checkout, so its own ci/scan never
// checks test text. Returns the tests' exit code.
func runOutsideCheckout(m *testing.M) int {
	dir, err := os.MkdirTemp("", "pdev-ghtool-test")
	if err != nil {
		panic(err)
	}
	defer os.RemoveAll(dir)
	if err := os.Chdir(dir); err != nil {
		panic(err)
	}
	hideRealPrograms(dir)
	registerTestBinary(dir)
	return m.Run()
}

// Puts a card that does nothing and a gh that fails first on PATH, so no test
// changes real cards or reaches GitHub. A test that checks either puts its own
// fake before them.
func hideRealPrograms(dir string) {
	bin := filepath.Join(dir, "bin")
	if err := os.Mkdir(bin, 0o700); err != nil {
		panic(err)
	}
	if err := os.WriteFile(filepath.Join(bin, "card"), []byte("#!/bin/sh\n"), 0o755); err != nil {
		panic(err)
	}
	if err := os.WriteFile(filepath.Join(bin, "gh"), []byte("#!/bin/sh\nexit 1\n"), 0o755); err != nil {
		panic(err)
	}
	if err := os.Setenv("PATH", bin+":"+os.Getenv("PATH")); err != nil {
		panic(err)
	}
}

// Writes the registry file an install writes for "github" into a config
// folder under dir, with this test binary as the program.
func registerTestBinary(dir string) {
	config := filepath.Join(dir, "config")
	entry, err := json.Marshal(map[string]any{
		"tool":    toolName,
		"program": findTestBinary(),
		"args":    []string{adapterMode},
	})
	if err != nil {
		panic(err)
	}
	registry := filepath.Join(config, "pde", "approval-adapters.d")
	if err := os.MkdirAll(registry, 0o700); err != nil {
		panic(err)
	}
	if err := os.WriteFile(filepath.Join(registry, "github.json"), entry, 0o600); err != nil {
		panic(err)
	}
	if err := os.Setenv("XDG_CONFIG_HOME", config); err != nil {
		panic(err)
	}
}

// Returns this test binary's path, which the registry names as the adapter
// program.
func findTestBinary() string {
	self, err := os.Executable()
	if err != nil {
		panic(err)
	}
	return self
}

// Sets the values a test passed in the environment, in the adapter program.
func applyTestValues() {
	for name, variable := range map[string]*time.Duration{
		mergePollEnv:   &mergePoll,
		cardTimeoutEnv: &cardTimeout,
	} {
		value, err := time.ParseDuration(os.Getenv(name))
		if err == nil {
			*variable = value
		}
	}
	if card := os.Getenv(cardProgramEnv); card != "" {
		cardProgram = func() (string, error) { return card, nil }
	}
}

// Returns the adapter the test registry names for "github", which starts this
// test binary.
func findGitHubAdapter(t *testing.T) approval.Adapter {
	t.Helper()
	adapter, err := approval.FindAdapter(toolName)
	if err != nil {
		t.Fatal(err)
	}
	return adapter
}

// discardStderr hides this program's messages for one test.
func discardStderr(t *testing.T) {
	t.Helper()
	approvaltest.Replace[io.Writer](t, &stderr, &strings.Builder{})
}

// Fills in what a record saved by pde-gh-write holds for approved, so the
// record can be run. The caller sets the ID, the state and the times.
func buildGitHubRecord(t *testing.T, rec approval.Record, approved approvedCommand) *approval.Record {
	t.Helper()
	payload, err := json.Marshal(approved)
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256(payload)
	approved.Directory = rec.Directory
	rec.Version = approval.RecordVersion
	rec.Tool = toolName
	rec.Adapter = findTestBinary()
	rec.Action = approved.Args[1]
	rec.Payload = payload
	rec.PayloadSHA256 = hex.EncodeToString(sum[:])
	rec.Card = buildCardOf(t, approved)
	return &rec
}

// Builds the card of approved from its saved arguments, as a prepare does.
func buildCardOf(t *testing.T, approved approvedCommand) approval.Card {
	t.Helper()
	req, err := parseFiledCommand(filedCommand{Args: approved.Args, Body: approved.Body})
	if err != nil {
		t.Fatal(err)
	}
	return buildPRCard(approved, listOptionsAndEmptiedTexts(req))
}

// Reads the gh command that pde-gh-write saved in a record's payload.
func decodeApprovedPayload(t *testing.T, rec *approval.Record) approvedCommand {
	t.Helper()
	var approved approvedCommand
	if err := json.Unmarshal(rec.Payload, &approved); err != nil {
		t.Fatal(err)
	}
	return approved
}
