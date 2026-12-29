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

// A long list with two items on one line must fail the run and name
// its place and kind, or the style rule goes unchecked again.
func TestRunReportsSharedLineLists(t *testing.T) {
	tests := []struct {
		name   string
		source string
		want   string
	}{
		{
			name:   "call",
			source: "package example\n\nvar total = add(1, 2, 3, 4)\n",
			want:   ":3:16: argument list has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			// Split parentheses do not excuse arguments that share a line.
			name:   "wrapped call",
			source: "package example\n\nvar total = add(\n\t1, 2,\n\t3, 4,\n)\n",
			want:   ":3:16: argument list has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			// The shared line is the one where a longer item ends.
			name:   "after a multi-line argument",
			source: "package example\n\nvar total = add(\n\t1,\n\t[]int{\n\t\t2,\n\t}, 3,\n\t4,\n)\n",
			want:   ":3:16: argument list has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			// One type for four names still means four parameters.
			name:   "signature",
			source: "package example\n\nfunc add(a, b, c, d int) {}\n",
			want:   ":3:9: parameter list has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			name:   "result list",
			source: "package example\n\nfunc split() (a, b, c, d int) { return }\n",
			want:   ":3:14: result list has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			name:   "type parameters of a function",
			source: "package example\n\nfunc pick[A, B, C, D any]() {}\n",
			want:   ":3:10: type parameter list has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			name:   "type parameters of a type",
			source: "package example\n\ntype set[A, B, C, D any] struct{}\n",
			want:   ":3:9: type parameter list has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			name:   "type arguments",
			source: "package example\n\nvar sets set[int, int, int, int]\n",
			want:   ":3:13: type argument list has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			name:   "literal",
			source: "package example\n\nvar primes = []int{2, 3, 5, 7}\n",
			want:   ":3:19: composite literal has 4 items and two share a line; put each on its own line, with a trailing comma\n",
		},
		{
			name:   "row of a test table",
			source: "package example\n\nvar tests = []struct{ a, b, c, d int }{\n\t{a: 1, b: 2, c: 3, d: 4},\n}\n",
			want:   ":4:2: composite literal has 4 items and two share a line; put each on its own line, with a trailing comma\n",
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

// Split lists, short lists and lists with no brackets of their own must
// pass, or the check would report code that already follows the rule.
func TestRunPassesListsTheRuleAllows(t *testing.T) {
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
			// A row that spans lines shares none with the row after it.
			name:   "split table of multi-line rows",
			source: "package example\n\nvar rows = [][]int{\n\t{\n\t\t1,\n\t},\n\t{\n\t\t2,\n\t},\n\t{\n\t\t3,\n\t},\n\t{\n\t\t4,\n\t},\n}\n",
		},
		{
			// The names of one field group sit in no brackets of their own.
			name:   "struct field names",
			source: "package example\n\ntype point struct{ a, b, c, d int }\n",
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
	want := "warning: lists of 4 or more items inside brackets in which two share a line: 2; run the same command without -warn to list them\n"
	if stdout.String() != want {
		t.Errorf("stdout = %q, want %q", stdout.String(), want)
	}
}
