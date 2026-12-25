package ghtool

import (
	"io"
	"path/filepath"
	"strings"
	"testing"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// The installer links gh, pde-gh-guard and pde-gh-write to one pde-gh
// binary, which starts its runner as a copy of itself. If the program name
// or first argument picked the wrong mode, gh would let writes through or a
// late approval would never run.
func TestMainPicksModeByName(t *testing.T) {
	cases := []struct {
		name   string
		args   []string
		code   int
		stderr string
	}{
		{name: "write", args: []string{"/home/me/.local/bin/pde-gh-write"}, code: exitRejected,
			stderr: "pde-gh-write: usage: pde-gh-write [--retry] pr {create|edit|comment|review|merge|ready|close|reopen} [gh arguments...]\n"},
		{name: "gh guard", args: []string{"/home/me/.local/bin/gh", "pr", "close", "7"}, code: exitRejected,
			stderr: prWriteMessage + "\n"},
		{name: "runner", args: []string{"pde-gh", approval.RunnerFlag, "ran"}, code: 5,
			stderr: "pde-gh-write: already ran ran, exit 5\npde-gh-write: to ask for approval again, rerun this exact command with --retry before pr\n"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			t.Setenv("PDE_GH_WRITE", "")
			if err := approval.Save(approval.Record{
				Shared: approval.Shared{ID: "ran", State: approval.StateRan, Exit: 5},
			}); err != nil {
				t.Fatal(err)
			}
			var output strings.Builder
			approvaltest.Replace[io.Writer](t, &stderr, &output)

			code := Main(tc.args)

			if code != tc.code || output.String() != tc.stderr {
				t.Errorf("exit %d with stderr %q, want %d with %q", code, output.String(), tc.code, tc.stderr)
			}
		})
	}
}

// An agent that asks pde-gh-write for help must get help, not a request in the
// user's approval queue that no one meant to send.
func TestRequestWriteHelpFilesNoRequest(t *testing.T) {
	forms := [][]string{
		{"-h"},
		{"pr", "create", "--help"},
		{"--retry", "pr", "merge", "7", "--squash", "--help"},
	}
	for _, args := range forms {
		t.Run(strings.Join(args, " "), func(t *testing.T) {
			state := t.TempDir()
			t.Setenv("XDG_STATE_HOME", state)
			var output strings.Builder
			approvaltest.Replace[io.Writer](t, &stdout, &output)
			discardStderr(t)

			code := Main(append([]string{"pde-gh-write"}, args...))

			if code != 0 || !strings.Contains(output.String(), "usage: pde-gh-write") {
				t.Errorf("exit %d with stdout %q, want 0 with usage", code, output.String())
			}
			// Any folder under pde counts, so a renamed request folder cannot hide a file.
			if files, _ := filepath.Glob(filepath.Join(state, "pde", "*", "*.json")); len(files) != 0 {
				t.Errorf("filed %d request files, want none", len(files))
			}
		})
	}
}
