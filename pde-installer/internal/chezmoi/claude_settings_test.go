package chezmoi

import (
	"bytes"
	"encoding/json"
	"os/exec"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

// Auto memory loads saved notes into every later Claude session. The
// modifier turns it off, keeps the user's other settings apart from hooks,
// and fails on a settings file it cannot read, so chezmoi leaves that file
// alone.
func TestSettingsModifierDisablesAutoMemory(t *testing.T) {
	t.Parallel()
	tests := []struct {
		name    string
		input   string
		want    map[string]any
		wantErr bool
	}{
		{
			name:  "missing-file",
			input: "",
			want:  map[string]any{"autoMemoryEnabled": false},
		},
		{
			name:  "existing-settings",
			input: `{"autoMemoryEnabled":true,"model":"opus","env":{"DISABLE_TELEMETRY":"1"}}`,
			want: map[string]any{
				"autoMemoryEnabled": false,
				"model":             "opus",
				"env":               map[string]any{"DISABLE_TELEMETRY": "1"},
			},
		},
		{
			name:    "invalid-json",
			input:   `{"model":`,
			wantErr: true,
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			script := filepath.Join("..", "..", "..", "chezmoi", "dot_claude", "modify_private_settings.json")
			command := exec.Command("sh", script)
			command.Stdin = bytes.NewBufferString(test.input)

			output, err := command.CombinedOutput()

			if test.wantErr {
				if err == nil || bytes.Contains(output, []byte("autoMemoryEnabled")) {
					t.Fatalf("modifier replaced unreadable settings: %v\n%s", err, output)
				}
				return
			}
			if err != nil {
				t.Fatalf("modifier failed: %v\n%s", err, output)
			}
			var got map[string]any
			if err := json.Unmarshal(output, &got); err != nil {
				t.Fatal(err)
			}
			if !reflect.DeepEqual(got, test.want) {
				t.Fatalf("settings = %#v, want %#v", got, test.want)
			}
		})
	}
}

// A hook listed twice under one event and matcher would run twice. Another
// command, or the same command under another matcher or event, is a separate
// hook and stays.
func TestClaudeSettingsDropsSameMatcherRepeats(t *testing.T) {
	t.Parallel()
	input := `{"hooks":{
		"SessionStart":[
			{"hooks":[{"type":"command","command":"herdr-hook session"}]},
			{"hooks":[{"type":"command","command":"herdr-hook session"}]}
		],
		"PreToolUse":[
			{"matcher":"Bash","hooks":[{"type":"command","command":"log-tool"},{"type":"command","command":"guard-commit"}]},
			{"matcher":"Edit","hooks":[{"type":"command","command":"log-tool"}]}
		],
		"Stop":[{"hooks":[{"type":"command","command":"herdr-hook session"}]}]
	}}`

	settings := runClaudeSettingsModifier(t, input)

	want := map[string][]string{
		"PreToolUse":   {"log-tool", "guard-commit", "log-tool"},
		"SessionStart": {"herdr-hook session"},
		"Stop":         {"herdr-hook session"},
	}
	if got := listHookCommands(settings); !reflect.DeepEqual(got, want) {
		t.Fatalf("hook commands = %q, want %q", got, want)
	}
}

// The modifier rewrites the user's own settings file, so it must keep each
// hook's matcher, fields and shape, and every other key. A hook with its own if
// filter, or with no command, is not a repeat.
func TestSettingsModifierKeepsDistinctHooksWhole(t *testing.T) {
	t.Parallel()
	input := `{"model":"opus","hooks":{
		"PreToolUse":[
			{"matcher":"Bash","hooks":[
				{"type":"command","command":"guard-a","timeout":10},
				{"type":"command","command":"guard-a","if":"Bash(git *)"},
				{"type":"prompt","prompt":"check the command"},
				{"type":"prompt","prompt":"check the path"}
			]},
			{"matcher":"Read","hooks":[]}
		],
		"Stop":[{"hooks":[{"type":"command","command":"notify","async":true}]}],
		"Notes":"not a list"
	}}`
	script := filepath.Join("..", "..", "..", "chezmoi", "dot_claude", "modify_private_settings.json")
	command := exec.Command("sh", script)
	command.Stdin = strings.NewReader(input)

	output, err := command.CombinedOutput()

	if err != nil {
		t.Fatalf("modifier failed: %v\n%s", err, output)
	}
	var got map[string]any
	if err := json.Unmarshal(output, &got); err != nil {
		t.Fatal(err)
	}
	want := map[string]any{
		"autoMemoryEnabled": false,
		"model":             "opus",
		"hooks": map[string]any{
			"PreToolUse": []any{
				map[string]any{
					"matcher": "Bash",
					"hooks": []any{
						map[string]any{"type": "command", "command": "guard-a", "timeout": float64(10)},
						map[string]any{"type": "command", "command": "guard-a", "if": "Bash(git *)"},
						map[string]any{"type": "prompt", "prompt": "check the command"},
						map[string]any{"type": "prompt", "prompt": "check the path"},
					},
				},
				map[string]any{
					"matcher": "Read",
					"hooks":   []any{},
				},
			},
			"Stop": []any{
				map[string]any{
					"hooks": []any{
						map[string]any{"type": "command", "command": "notify", "async": true},
					},
				},
			},
			"Notes": "not a list",
		},
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("settings = %#v, want %#v", got, want)
	}
}

// The hooks part of ~/.claude/settings.json.
type claudeSettings struct {
	Hooks map[string][]struct {
		Hooks []struct {
			Command string `json:"command"`
		} `json:"hooks"`
	} `json:"hooks"`
}

// Runs the settings modifier on input and decodes the hooks it writes.
func runClaudeSettingsModifier(t *testing.T, input string) claudeSettings {
	t.Helper()
	script := filepath.Join("..", "..", "..", "chezmoi", "dot_claude", "modify_private_settings.json")
	command := exec.Command("sh", script)
	command.Stdin = strings.NewReader(input)
	output, err := command.CombinedOutput()
	if err != nil {
		t.Fatalf("modifier failed: %v\n%s", err, output)
	}
	var settings claudeSettings
	if err := json.Unmarshal(output, &settings); err != nil {
		t.Fatal(err)
	}
	return settings
}

// Lists each event's hook commands in file order.
func listHookCommands(settings claudeSettings) map[string][]string {
	commands := map[string][]string{}
	for event, groups := range settings.Hooks {
		for _, group := range groups {
			for _, hook := range group.Hooks {
				commands[event] = append(commands[event], hook.Command)
			}
		}
	}
	return commands
}
