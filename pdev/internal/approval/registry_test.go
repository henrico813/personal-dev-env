package approval

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// Writes one registry file named name under the test's XDG_CONFIG_HOME.
func writeRegistryFile(t *testing.T, name, entry string) {
	t.Helper()
	dir := filepath.Join(os.Getenv("XDG_CONFIG_HOME"), "pde", "approval-adapters.d")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, name), []byte(entry), 0o600); err != nil {
		t.Fatal(err)
	}
}

// Two installs that both register a tool must not leave the choice of program
// to file order. The user needs both file names to remove one.
func TestFindAdapterRefusesClash(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	writeRegistryFile(t, "tracker.json", `{"tool": "tracker", "program": "/bin/true"}`)
	writeRegistryFile(t, "tracker-copy.json", `{"tool": "tracker", "program": "/bin/false"}`)

	_, err := FindAdapter("tracker")

	namesFirst := isErrorWith(err, "tracker.json")
	namesCopy := isErrorWith(err, "tracker-copy.json")
	if !namesFirst || !namesCopy {
		t.Errorf("FindAdapter() = %v, want an error naming both files", err)
	}
}

// No tool has an adapter without a registry file, so the user picks every
// program that can change a tool. A tool no file names must be refused by
// name, so the user knows which file to install.
func TestFindAdapterRefusesUnregisteredTool(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	writeRegistryFile(t, "tracker.json", `{"tool": "tracker", "program": "/bin/true"}`)

	_, err := FindAdapter("github")

	if !isErrorWith(err, `no approval adapter is registered for "github"`) {
		t.Errorf("FindAdapter() = %v, want an error that names the unregistered tool", err)
	}
}

// moshi-hook refuses such a name as the source of a phone question, so the
// tool would fail only at the phone. The user needs the file name to fix it.
func TestFindAdapterRefusesBadToolNames(t *testing.T) {
	for _, tc := range []struct {
		name string
		tool string
	}{
		{
			name: "capital letter",
			tool: "Tracker",
		},
		{
			name: "33 characters",
			tool: strings.Repeat("a", 33),
		},
		{
			name: "starts with a dash",
			tool: "-tracker",
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_CONFIG_HOME", t.TempDir())
			writeRegistryFile(t, "tracker.json", `{"tool": "`+tc.tool+`", "program": "/bin/true"}`)

			_, err := FindAdapter(tc.tool)

			if !isErrorWith(err, "tracker.json: tool") {
				t.Errorf("FindAdapter() = %v, want an error naming tracker.json and its tool", err)
			}
		})
	}
}

// The pattern allows a name of up to 32 characters, the longest moshi-hook
// accepts. FindAdapter must accept one of exactly that length, or a tool
// with a long name could never be registered.
func TestFindAdapterAccepts32CharacterTool(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	tool := strings.Repeat("a", 32)
	writeRegistryFile(t, "tracker.json", `{"tool": "`+tool+`", "program": "/bin/true"}`)

	adapter, err := FindAdapter(tool)

	if err != nil {
		t.Fatalf("FindAdapter() = %v, want the adapter of a 32-character tool", err)
	}
	if adapter.Tool() != tool {
		t.Errorf("FindAdapter() found the tool %q, want %q", adapter.Tool(), tool)
	}
}

// A relative program would start from the agent's request folder, so the
// agent could pick which program runs. FindAdapter must refuse it.
func TestFindAdapterRefusesRelativeProgram(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	wd, err := os.Getwd()
	if err != nil {
		t.Fatal(err)
	}
	relative, err := filepath.Rel(wd, "/bin/true")
	if err != nil {
		t.Fatal(err)
	}
	writeRegistryFile(t, "demo.json", `{"tool": "demo", "program": "`+relative+`"}`)

	_, err = FindAdapter("demo")

	if err == nil {
		t.Errorf("FindAdapter() accepted the relative program %q", relative)
	}
}

// The program the registry names for a tool must be the one that runs, and Run
// must send it the payload PrepareRequest froze. Otherwise the user approves
// one change and another runs, or a failed run is saved as a success.
func TestFindAdapterProgramRunsPreparedPayload(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	other := writeProgram(t, "exit 1")
	demo := writeProgram(t, `cat > "$0.$1.in"
case $1 in
prepare) echo '{"protocol": 1, "payload": {"add": ["rule one"]}, "card": {"full": "+ rule one", "risk": "normal", "phone": "ask"}}' ;;
run) echo '{"protocol": 1, "exit": 3, "output": "half added", "key": "app-31"}' ;;
esac`)
	writeRegistryFile(t, "other.json", `{"tool": "other", "program": "`+other.entry.Program+`"}`)
	writeRegistryFile(t, "demo.json", `{"tool": "demo", "program": "`+demo.entry.Program+`"}`)
	dir := t.TempDir()

	adapter, err := FindAdapter("demo")
	if err != nil {
		t.Fatal(err)
	}
	prepared, err := adapter.PrepareRequest(context.Background(), "add-rules", []byte(`{"add": "rule one"}`), dir)
	if err != nil {
		t.Fatal(err)
	}
	result, err := adapter.Run(context.Background(), RunInput{
		ID:        makeTestID("req1"),
		Action:    "add-rules",
		Directory: dir,
		Payload:   prepared.Payload,
	})

	if prepared.Card.Full != "+ rule one" {
		t.Errorf("PrepareRequest() card shows %q, want the program's card", prepared.Card.Full)
	}
	ran := err == nil
	hasExit := result.Exit == 3
	hasKey := result.Key == "app-31"
	if !ran || !hasExit || !hasKey {
		t.Errorf("Run() = %+v, %v, want the program's exit 3 and key", result, err)
	}
	sent, err := os.ReadFile(demo.entry.Program + ".run.in")
	if !strings.Contains(string(sent), `"payload":{"add":["rule one"]}`) {
		t.Errorf("run got %q (%v), want the prepared payload", sent, err)
	}
}
