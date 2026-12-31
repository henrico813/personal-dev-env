package chezmoi

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"testing"
	"text/template"
)

// Renders the registry file of one tool's approval adapter, such as
// "github.json.tmpl", for an install into home with the given tiers.
func renderAdapterFile(t *testing.T, file, home string, tiers ...any) string {
	t.Helper()
	name := filepath.Join("dot_config", "pde", "approval-adapters.d", file)
	data, err := os.ReadFile(filepath.Join(findRepoRoot(t), "chezmoi", name))
	if err != nil {
		t.Fatal(err)
	}
	functions := template.FuncMap{
		"has": func(needle any, list []any) bool { return slices.Contains(list, needle) },
	}
	tmpl, err := template.New(name).Option("missingkey=error").Funcs(functions).Parse(string(data))
	if err != nil {
		t.Fatal(err)
	}
	values := map[string]any{
		"chezmoi": map[string]string{"destDir": home},
		"pde":     map[string]any{"tiers": tiers},
	}
	var output bytes.Buffer
	if err := tmpl.Execute(&output, values); err != nil {
		t.Fatal(err)
	}
	return output.String()
}

// The registry files the installer writes, each with the program its tool
// needs installed.
var adapterFiles = []struct {
	file    string
	tool    string
	program string
	args    []any
}{
	{
		file:    "github.json.tmpl",
		tool:    "github",
		program: "pde-gh",
		args:    []any{"approval-adapter"},
	},
	{
		file:    "hub-rules.json.tmpl",
		tool:    "hub-rules",
		program: "hub",
		args:    []any{"approval"},
	},
	{
		file:    "hub-auto-run.json.tmpl",
		tool:    "hub-auto-run",
		program: "hub",
		args:    []any{"approval"},
	},
	{
		file:    "terms.json.tmpl",
		tool:    "terms",
		program: "terms",
		args:    []any{"approval"},
	},
}

// No request is filed for a tool until a registry file names its installed
// adapter program. A wrong path or name here stops every approval of that
// tool, such as each pull request write or each change to a hub's rules.
func TestAdapterFileNamesInstalledProgram(t *testing.T) {
	for _, adapter := range adapterFiles {
		t.Run(adapter.tool, func(t *testing.T) {
			full := renderAdapterFile(
				t,
				adapter.file,
				"/dest",
				"terminal",
				"workstation",
				"development",
			)

			var entry map[string]any
			if err := json.Unmarshal([]byte(full), &entry); err != nil {
				t.Fatalf("full install renders %q (%v), want one JSON object", full, err)
			}
			want := map[string]any{
				"tool":    adapter.tool,
				"program": "/dest/.local/bin/" + adapter.program,
				"args":    adapter.args,
			}
			if !reflect.DeepEqual(entry, want) {
				t.Errorf("full install registers %v, want %v", entry, want)
			}
		})
	}
}

// Only the development tier installs the adapter programs. Without it each
// file must render empty, which makes chezmoi remove it, or the registry
// names a missing program.
func TestAdapterFileEmptyWithoutDevelopmentTier(t *testing.T) {
	for _, adapter := range adapterFiles {
		t.Run(adapter.tool, func(t *testing.T) {
			client := renderAdapterFile(
				t,
				adapter.file,
				"/dest",
				"terminal",
				"workstation",
			)

			if strings.TrimSpace(client) != "" {
				t.Errorf("an install without %s renders %q, want an empty file", adapter.program, client)
			}
		})
	}
}
