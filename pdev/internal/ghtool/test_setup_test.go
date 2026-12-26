package ghtool

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// The failing approveProgram keeps go test from reaching your Herdr or phone
// through pde-pr-approve, and the no-op runnerStart from starting the test
// binary as a runner. A test that needs either sets up a fake itself.
func TestMain(m *testing.M) {
	runnerStart = func(*approval.Record) {}
	approveProgram = func() (string, error) { return "", errors.New("tests set approveProgram") }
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
	hideRealCard(dir)
	return m.Run()
}

// Puts a card command that does nothing first on PATH, so merge tests never
// change real cards. A test that checks card puts its own fake before it.
func hideRealCard(dir string) {
	bin := filepath.Join(dir, "bin")
	if err := os.Mkdir(bin, 0o700); err != nil {
		panic(err)
	}
	if err := os.WriteFile(filepath.Join(bin, "card"), []byte("#!/bin/sh\n"), 0o755); err != nil {
		panic(err)
	}
	if err := os.Setenv("PATH", bin+":"+os.Getenv("PATH")); err != nil {
		panic(err)
	}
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
	rec.Adapter = "pde-gh"
	rec.Action = approved.Args[1]
	rec.Payload = payload
	rec.PayloadSHA256 = hex.EncodeToString(sum[:])
	rec.Card = buildPRCard(approved)
	return &rec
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
