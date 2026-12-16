package chezmoi

import (
	"bytes"
	"encoding/json"
	"os"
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

// Inside a Claude bridge turn Claude Code fires the user's hooks, so a Moshi
// alert would reach the phone twice. Outside Pi every hook must still run.
func TestClaudeSettingsHooksRunOnlyOutsidePi(t *testing.T) {
	t.Parallel()
	settings := runClaudeSettingsModifier(t, `{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"printf ran > \"$MARK\""}]}]}}`)
	command := settings.Hooks["Stop"][0].Hooks[0].Command
	tests := []struct {
		name    string
		env     []string
		wantRan bool
	}{
		{
			name:    "inside-pi",
			env:     []string{"PI_CODING_AGENT=true"},
			wantRan: false,
		},
		{
			name:    "outside-pi",
			env:     nil,
			wantRan: true,
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			mark := filepath.Join(t.TempDir(), "mark")
			hook := exec.Command("sh", "-c", command)
			hook.Env = append(append(listEnvironmentWithoutPi(), "MARK="+mark), test.env...)

			output, err := hook.CombinedOutput()

			if err != nil {
				t.Fatalf("hook failed: %v\n%s", err, output)
			}
			_, statErr := os.Stat(mark)
			if ran := statErr == nil; ran != test.wantRan {
				t.Fatalf("hook ran = %v, want %v; command %q", ran, test.wantRan, command)
			}
		})
	}
}

// Every install runs the modifier again, and Herdr or Moshi may add or rewrite
// hooks between installs, so each command must carry the Pi test exactly once.
func TestClaudeSettingsGuardsEachHookOnce(t *testing.T) {
	t.Parallel()
	const skip = `[ -n "$PI_CODING_AGENT" ] && exit 0; `
	input := `{"hooks":{
		"PreToolUse":[
			{"matcher":"Bash","hooks":[{"type":"command","command":"guard-a"},{"type":"command","command":"guard-b"}]},
			{"hooks":[{"type":"command","command":"[ -n \"$PI_CODING_AGENT\" ] && exit 0; notify"}]}
		],
		"SessionStart":[{"hooks":[{"type":"command","command":"herdr-hook session"}]}]
	}}`

	once := runClaudeSettingsModifier(t, input)
	encoded, err := json.Marshal(once)
	if err != nil {
		t.Fatal(err)
	}
	twice := runClaudeSettingsModifier(t, string(encoded))

	want := map[string][]string{
		"PreToolUse":   {skip + "guard-a", skip + "guard-b", skip + "notify"},
		"SessionStart": {skip + "herdr-hook session"},
	}
	if got := listHookCommands(twice); !reflect.DeepEqual(got, want) {
		t.Fatalf("hook commands = %q, want %q", got, want)
	}
}

// Reinstalling Herdr adds its hook again beside the guarded copy, so it would
// run twice. The same command under another matcher is a separate hook and stays.
func TestClaudeSettingsDropsSameMatcherRepeats(t *testing.T) {
	t.Parallel()
	const skip = `[ -n "$PI_CODING_AGENT" ] && exit 0; `
	input := `{"hooks":{
		"SessionStart":[
			{"hooks":[{"type":"command","command":"[ -n \"$PI_CODING_AGENT\" ] && exit 0; herdr-hook session"}]},
			{"hooks":[{"type":"command","command":"herdr-hook session"}]}
		],
		"PreToolUse":[
			{"matcher":"Bash","hooks":[{"type":"command","command":"log-tool"}]},
			{"matcher":"Edit","hooks":[{"type":"command","command":"log-tool"}]}
		]
	}}`

	settings := runClaudeSettingsModifier(t, input)

	want := map[string][]string{
		"PreToolUse":   {skip + "log-tool", skip + "log-tool"},
		"SessionStart": {skip + "herdr-hook session"},
	}
	if got := listHookCommands(settings); !reflect.DeepEqual(got, want) {
		t.Fatalf("hook commands = %q, want %q", got, want)
	}
}

// The modifier rewrites the user's own settings file, so apart from the Pi
// test it must keep each hook's matcher, fields and shape, and every other key.
func TestClaudeSettingsKeepsEveryHookField(t *testing.T) {
	t.Parallel()
	const skip = `[ -n "$PI_CODING_AGENT" ] && exit 0; `
	input := `{"model":"opus","hooks":{
		"PreToolUse":[
			{"matcher":"Bash","hooks":[
				{"type":"command","command":"guard-a","timeout":10},
				{"type":"prompt","prompt":"check the command"}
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
						map[string]any{"type": "command", "command": skip + "guard-a", "timeout": float64(10)},
						map[string]any{"type": "prompt", "prompt": "check the command"},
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
						map[string]any{"type": "command", "command": skip + "notify", "async": true},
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

// The test process environment without PI_CODING_AGENT, as outside Pi.
func listEnvironmentWithoutPi() []string {
	var environment []string
	for _, entry := range os.Environ() {
		if !strings.HasPrefix(entry, "PI_CODING_AGENT=") {
			environment = append(environment, entry)
		}
	}
	return environment
}
