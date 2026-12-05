package chezmoi

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"pde-installer/internal/testfile"
)

// A stand-in pi that writes each argument it gets on its own line.
const fakePiScript = "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/pi-arguments\"\n"

// Verifies that regent starts Pi with the regent extension and each
// installed hook, then the caller's arguments, and skips a hook that is
// not installed. Without the Herdr hook, Herdr never learns a regent
// hub's session, so hub handoff cannot check it.
func TestRegentPassesInstalledHooksAndArguments(t *testing.T) {
	home, regent := installRegent(t)
	testfile.WriteExecutable(
		t,
		filepath.Join(home, ".local", "bin", "pi"),
		fakePiScript,
	)

	output, err := runRegent(
		home,
		regent,
		"--model",
		"opencode-go/claude-haiku-5-5",
	)
	if err != nil {
		t.Fatalf("regent failed: %v\n%s", err, output)
	}

	want := strings.Join(
		[]string{
			"-ne",
			"-na",
			"-e",
			"/checkout/regent/index.ts",
			"-e",
			filepath.Join(home, ".pi", "agent", "extensions", "herdr-agent-state.ts"),
			"--model",
			"opencode-go/claude-haiku-5-5",
		},
		"\n",
	) + "\n"
	if got := readHomeFile(t, home, "pi-arguments"); got != want {
		t.Errorf("pi arguments = %q, want %q", got, want)
	}
}

// Verifies that regent --pi-args prints the arguments regent gives Pi,
// one a line. hub handoff starts a regent hub with them, so a wrong
// line starts that hub without regent or without the Herdr hook.
func TestRegentPiArgsListsStartArguments(t *testing.T) {
	home, regent := installRegent(t)

	output, err := runRegent(
		home,
		regent,
		"--pi-args",
	)
	if err != nil {
		t.Fatalf("regent --pi-args failed: %v\n%s", err, output)
	}

	want := strings.Join(
		[]string{
			"-ne",
			"-na",
			"-e",
			"/checkout/regent/index.ts",
			"-e",
			filepath.Join(home, ".pi", "agent", "extensions", "herdr-agent-state.ts"),
		},
		"\n",
	) + "\n"
	if string(output) != want {
		t.Errorf("regent --pi-args = %q, want %q", output, want)
	}
}

// Verifies that regent --pi-args fails, and names the fix, when
// Herdr's Pi hook is missing. A hub that hub handoff started without
// the hook would never report its session, so it could not hand off.
func TestRegentPiArgsNeedsHerdrHook(t *testing.T) {
	home, regent := installRegent(t)
	hook := filepath.Join(home, ".pi", "agent", "extensions", "herdr-agent-state.ts")
	if err := os.Remove(hook); err != nil {
		t.Fatal(err)
	}

	output, err := runRegent(
		home,
		regent,
		"--pi-args",
	)

	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatalf("regent --pi-args = %q, %v, want a failed exit", output, err)
	}
	if !strings.Contains(string(exitErr.Stderr), "herdr integration install pi") {
		t.Errorf("stderr = %q, want the install command", exitErr.Stderr)
	}
}

// Renders regent for full from the checkout /checkout into a new home,
// with Herdr's Pi hook installed and Moshi's not. Returns the home and
// regent's path.
func installRegent(t *testing.T) (string, string) {
	t.Helper()
	text, err := renderTemplateForCheckout(
		t,
		"dot_local/bin/executable_regent.tmpl",
		"full",
		"tokyo-night",
		"/checkout",
	)
	if err != nil {
		t.Fatal(err)
	}
	home := t.TempDir()
	regent := filepath.Join(home, ".local", "bin", "regent")
	testfile.WriteExecutable(t, regent, text)
	hook := filepath.Join(home, ".pi", "agent", "extensions", "herdr-agent-state.ts")
	if err := os.MkdirAll(filepath.Dir(hook), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(hook, []byte("// hook\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	return home, regent
}

// Runs regent with args, HOME set to home, and only home's .local/bin
// and the system folders on PATH. Returns its standard output.
func runRegent(home, regent string, args ...string) ([]byte, error) {
	command := exec.Command(regent, args...)
	command.Env = []string{
		"HOME=" + home,
		"PATH=" + filepath.Join(home, ".local", "bin") + ":/usr/bin:/bin",
	}
	return command.Output()
}
