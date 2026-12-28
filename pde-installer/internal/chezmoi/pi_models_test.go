package chezmoi

import (
	"bytes"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"testing"
)

// Pi must offer the goog models OpenCode lists, so regent and pi -p can run
// them, and keep providers the user added by hand.
func TestPiModifierAddsGoogKeepsOthers(t *testing.T) {
	t.Parallel()
	home := t.TempDir()
	writeOpenCodeConfig(t, home, `{
		"providers": {
			"goog": {
				"settings": {"baseURL": "http://llm.example:4000/v1"},
				"models": {"muse-glimmer-1.5": {}, "qwen3.8-flash-next": {}}
			}
		}
	}`)

	output := runPiModelsModifier(t, home, `{"providers": {"local": {"baseUrl": "http://localhost:11434/v1"}}}`)

	var got map[string]any
	if err := json.Unmarshal(output, &got); err != nil {
		t.Fatal(err)
	}
	want := map[string]any{
		"providers": map[string]any{
			"local": map[string]any{"baseUrl": "http://localhost:11434/v1"},
			"goog": map[string]any{
				"name":    "Goog",
				"baseUrl": "http://llm.example:4000/v1",
				"api":     "openai-completions",
				"apiKey":  `!cat "$HOME/.config/opencode/goog.key"`,
				"models": []any{
					map[string]any{"id": "muse-glimmer-1.5"},
					map[string]any{"id": "qwen3.8-flash-next"},
				},
			},
		},
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("config = %#v, want %#v", got, want)
	}
}

// When OpenCode's config has no goog models, such as without the key
// file, the modifier keeps the goog provider Pi already has.
func TestPiModifierKeepsFileWithoutModels(t *testing.T) {
	t.Parallel()
	home := t.TempDir()
	writeOpenCodeConfig(t, home, `{"providers": {"goog": {"settings": {"baseURL": "http://llm.example:4000/v1"}, "models": {}}}}`)
	input := `{"providers": {"goog": {"models": [{"id": "goog-main-med"}]}}}`

	output := runPiModelsModifier(t, home, input)

	var got, want any
	if err := json.Unmarshal(output, &got); err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal([]byte(input), &want); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("config = %#v, want %#v", got, want)
	}
}

// Writes the opencode.json that OpenCode's modifier leaves under home.
func writeOpenCodeConfig(t *testing.T, home, config string) {
	t.Helper()
	dir := filepath.Join(home, ".config", "opencode")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "opencode.json"), []byte(config), 0o600); err != nil {
		t.Fatal(err)
	}
}

// Runs the Pi models.json modifier on input with HOME set to home.
func runPiModelsModifier(t *testing.T, home, input string) []byte {
	t.Helper()
	script := filepath.Join("..", "..", "..", "chezmoi", "dot_pi", "agent", "modify_models.json")
	command := exec.Command("sh", script)
	command.Env = append(os.Environ(), "HOME="+home)
	command.Stdin = bytes.NewBufferString(input)
	output, err := command.Output()
	if err != nil {
		t.Fatalf("modifier failed: %v", err)
	}
	return output
}
