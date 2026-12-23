package main

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"
)

// A folder that holds one Go file, example.go, with the given source.
func writeExampleFile(t *testing.T, source string) string {
	t.Helper()
	dir := t.TempDir()
	path := filepath.Join(dir, "example.go")
	if err := os.WriteFile(path, []byte(source), 0o644); err != nil {
		t.Fatal(err)
	}
	return dir
}

// A long list with two arguments on one line must fail the run and
// name its place, or the style rule goes unchecked again.
func TestRunReportsSharedLineLists(t *testing.T) {
	tests := []struct {
		name   string
		source string
		want   string
	}{
		{
			name:   "call",
			source: "package example\n\nvar total = add(1, 2, 3, 4)\n",
			want:   ":3:16: call has 4 arguments and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			// Split parentheses do not excuse arguments that share a line.
			name:   "wrapped call",
			source: "package example\n\nvar total = add(\n\t1, 2,\n\t3, 4,\n)\n",
			want:   ":3:16: call has 4 arguments and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			// The shared line is the one where a longer argument ends.
			name:   "after a multi-line argument",
			source: "package example\n\nvar total = add(\n\t1,\n\t[]int{\n\t\t2,\n\t}, 3,\n\t4,\n)\n",
			want:   ":3:16: call has 4 arguments and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			// One type for four names still means four parameters.
			name:   "signature",
			source: "package example\n\nfunc add(a, b, c, d int) {}\n",
			want:   ":3:9: signature has 4 arguments and two share a line; put each on its own line, with a trailing comma\n",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			dir := writeExampleFile(t, tt.source)
			var stdout, stderr bytes.Buffer

			exitCode := run([]string{dir}, &stdout, &stderr)

			if exitCode != exitFindings {
				t.Errorf("exit code = %d, want %d", exitCode, exitFindings)
			}
			want := filepath.Join(dir, "example.go") + tt.want
			if stdout.String() != want {
				t.Errorf("stdout = %q, want %q", stdout.String(), want)
			}
		})
	}
}

// The split form and short lists must pass, or the check would report
// code that already follows the rule.
func TestRunPassesSplitAndShortLists(t *testing.T) {
	tests := []struct {
		name   string
		source string
	}{
		{
			name:   "split call",
			source: "package example\n\nvar total = add(\n\t1,\n\t2,\n\t3,\n\t4,\n)\n",
		},
		{
			name:   "split signature",
			source: "package example\n\nfunc add(\n\ta int,\n\tb int,\n\tc int,\n\td int,\n) {\n}\n",
		},
		{
			name:   "three arguments on one line",
			source: "package example\n\nvar total = add(1, 2, 3)\n",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			dir := writeExampleFile(t, tt.source)
			var stdout, stderr bytes.Buffer

			exitCode := run([]string{dir}, &stdout, &stderr)

			if exitCode != exitClean {
				t.Errorf("exit code = %d, want %d", exitCode, exitClean)
			}
			if stdout.Len() != 0 {
				t.Errorf("stdout = %q, want none", stdout.String())
			}
		})
	}
}

// With -warn, lists not split yet must not fail make check, and the
// count must still show how many are left to fix.
func TestRunWarnCountsWithoutFailing(t *testing.T) {
	dir := writeExampleFile(
		t,
		"package example\n\nvar total = add(1, 2, 3, 4)\n\nvar other = add(5, 6, 7, 8)\n",
	)
	var stdout, stderr bytes.Buffer

	exitCode := run([]string{"-warn", dir}, &stdout, &stderr)

	if exitCode != exitClean {
		t.Errorf("exit code = %d, want %d", exitCode, exitClean)
	}
	want := "warning: calls or signatures of 4 or more arguments in which two share a line: 2; run the same command without -warn to list them\n"
	if stdout.String() != want {
		t.Errorf("stdout = %q, want %q", stdout.String(), want)
	}
}
