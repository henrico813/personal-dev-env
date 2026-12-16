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

// The Claude bridge must run pde's claude, the version OpenCode runs, and keep
// keys the user added to its config by hand.
func TestBridgeModifierSetsOnlyClaudePath(t *testing.T) {
	t.Parallel()
	home := t.TempDir()
	claude := filepath.Join(home, ".local", "bin", "claude")
	tests := []struct {
		name  string
		input string
		want  map[string]any
	}{
		{
			name:  "missing-file",
			input: "",
			want: map[string]any{
				"provider": map[string]any{"pathToClaudeCodeExecutable": claude},
			},
		},
		{
			name:  "user-keys",
			input: `{"provider":{"pathToClaudeCodeExecutable":"/opt/old/claude","userFlag":false},"userSection":{"enabled":true}}`,
			want: map[string]any{
				"provider": map[string]any{
					"pathToClaudeCodeExecutable": claude,
					"userFlag":                   false,
				},
				"userSection": map[string]any{"enabled": true},
			},
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			script := filepath.Join("..", "..", "..", "chezmoi", "dot_pi", "agent", "modify_claude-bridge.json")
			command := exec.Command("sh", script)
			command.Env = append(os.Environ(), "HOME="+home)
			command.Stdin = bytes.NewBufferString(test.input)

			output, err := command.CombinedOutput()

			if err != nil {
				t.Fatalf("modifier failed: %v\n%s", err, output)
			}
			var got map[string]any
			if err := json.Unmarshal(output, &got); err != nil {
				t.Fatal(err)
			}
			if !reflect.DeepEqual(got, test.want) {
				t.Fatalf("config = %#v, want %#v", got, test.want)
			}
		})
	}
}
