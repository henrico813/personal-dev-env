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

// Renders the registry file of the "github" approval adapter for an install
// into home with the given tiers.
func renderGitHubAdapterFile(t *testing.T, home string, tiers ...any) string {
	t.Helper()
	name := filepath.Join("dot_config", "pde", "approval-adapters.d", "github.json.tmpl")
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

// pde-gh-write files no request until a registry file names the installed
// pde-gh as the adapter of "github", so a wrong path or name here stops
// every pull request approval.
func TestAdapterFileNamesInstalledProgram(t *testing.T) {
	full := renderGitHubAdapterFile(t, "/dest", "terminal", "workstation", "development")

	var entry map[string]any
	if err := json.Unmarshal([]byte(full), &entry); err != nil {
		t.Fatalf("full install renders %q (%v), want one JSON object", full, err)
	}
	want := map[string]any{
		"tool":    "github",
		"program": "/dest/.local/bin/pde-gh",
		"args":    []any{"approval-adapter"},
	}
	if !reflect.DeepEqual(entry, want) {
		t.Errorf("full install registers %v, want %v", entry, want)
	}
}

// Only the development tier installs pde-gh. Without it the file must render
// empty, which makes chezmoi remove it, or the registry names a missing program.
func TestAdapterFileEmptyWithoutDevelopmentTier(t *testing.T) {
	client := renderGitHubAdapterFile(t, "/dest", "terminal", "workstation")

	if strings.TrimSpace(client) != "" {
		t.Errorf("an install without pde-gh renders %q, want an empty file", client)
	}
}
