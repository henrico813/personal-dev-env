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

// A stand-in pi that writes each argument it gets on its own line, and
// the OpenCode session ID it sees, or "unset".
const fakePiScript = "#!/bin/sh\n" +
	"printf '%s\\n' \"$@\" > \"$HOME/pi-arguments\"\n" +
	"printf '%s\\n' \"${OPENCODE_SESSION_ID-unset}\" > \"$HOME/pi-session\"\n"

// Verifies that regent starts Pi with the installed regent copy, the
// Claude bridge right after it and each installed hook, then the
// caller's arguments, and skips a hook that is not installed. Without
// the bridge, Pi lists no Claude models and a regent hub cannot start.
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
		"claude-bridge/claude-sonnet-5-5",
	)
	if err != nil {
		t.Fatalf("regent failed: %v\n%s", err, output)
	}

	want := strings.Join(
		[]string{
			"-ne",
			"-na",
			"-e",
			filepath.Join(home, ".local", "share", "pde", "regent", "index.ts"),
			"-e",
			buildBridgePath(home),
			"-e",
			filepath.Join(home, ".pi", "agent", "extensions", "herdr-agent-state.ts"),
			"--model",
			"claude-bridge/claude-sonnet-5-5",
		},
		"\n",
	) + "\n"
	if got := readHomeFile(t, home, "pi-arguments"); got != want {
		t.Errorf("pi arguments = %q, want %q", got, want)
	}
}

// Verifies that regent --pi-args prints the arguments regent gives Pi,
// one a line. hub handoff starts a regent hub with them, so a wrong
// line starts that hub without regent, the bridge or the Herdr hook.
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
			filepath.Join(home, ".local", "share", "pde", "regent", "index.ts"),
			"-e",
			buildBridgePath(home),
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

// Verifies that regent refuses, in both modes, when the regent copy or
// the bridge is missing, and names the file and the install that adds
// it. Pi would otherwise start with no regent screen or no Claude
// models, and the hub would fail later with a less clear error.
func TestRegentRefusesMissingFile(t *testing.T) {
	tests := []struct {
		name string
		file func(home string) string
		args []string
	}{
		{
			name: "regent-copy-pi-args",
			file: func(home string) string {
				return filepath.Join(home, ".local", "share", "pde", "regent", "index.ts")
			},
			args: []string{"--pi-args"},
		},
		{
			name: "bridge-start",
			file: buildBridgePath,
			args: []string{"--model", "claude-bridge/claude-sonnet-5-5"},
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			home, regent := installRegent(t)
			testfile.WriteExecutable(
				t,
				filepath.Join(home, ".local", "bin", "pi"),
				fakePiScript,
			)
			missing := tt.file(home)
			if err := os.Remove(missing); err != nil {
				t.Fatal(err)
			}

			output, err := runRegent(home, regent, tt.args...)

			var exitErr *exec.ExitError
			if !errors.As(err, &exitErr) {
				t.Fatalf("regent = %q, %v, want a failed exit", output, err)
			}
			if exitErr.ExitCode() != 3 {
				t.Errorf("exit code = %d, want 3, which hub handoff reads as a refusal", exitErr.ExitCode())
			}
			want := "regent: " + missing + " is missing; run pde-installer install"
			if !strings.Contains(string(exitErr.Stderr), want) {
				t.Errorf("stderr = %q, want %q", exitErr.Stderr, want)
			}
			if _, err := os.Stat(filepath.Join(home, "pi-arguments")); err == nil {
				t.Error("regent started pi with a missing file")
			}
		})
	}
}

// Verifies that regent clears an OpenCode session ID before Pi starts.
// An inherited ID would make hub take the Pi hub for that OpenCode
// session, so a handoff would check and review the wrong session.
func TestRegentClearsOpenCodeSessionVariable(t *testing.T) {
	home, regent := installRegent(t)
	testfile.WriteExecutable(
		t,
		filepath.Join(home, ".local", "bin", "pi"),
		fakePiScript,
	)
	command := buildRegentCommand(home, regent)
	command.Env = append(command.Env, "OPENCODE_SESSION_ID=ses_inherited")

	output, err := command.Output()
	if err != nil {
		t.Fatalf("regent failed: %v\n%s", err, output)
	}

	if got := readHomeFile(t, home, "pi-session"); got != "unset\n" {
		t.Errorf("OPENCODE_SESSION_ID in pi = %q, want it unset", got)
	}
}

// Renders regent for full into a new home that has the regent copy,
// the bridge and Herdr's Pi hook, and not Moshi's hook. Returns the
// home and regent's path.
func installRegent(t *testing.T) (string, string) {
	t.Helper()
	text, err := renderTemplate(t, "dot_local/bin/executable_regent.tmpl", "full")
	if err != nil {
		t.Fatal(err)
	}
	home := t.TempDir()
	regent := filepath.Join(home, ".local", "bin", "regent")
	testfile.WriteExecutable(t, regent, text)
	for _, file := range []string{
		filepath.Join(home, ".local", "share", "pde", "regent", "index.ts"),
		buildBridgePath(home),
		filepath.Join(home, ".pi", "agent", "extensions", "herdr-agent-state.ts"),
	} {
		if err := os.MkdirAll(filepath.Dir(file), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(file, []byte("// extension\n"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	return home, regent
}

// The Claude bridge's entry file under home, where pde-installer's npm
// install puts it.
func buildBridgePath(home string) string {
	return filepath.Join(home, ".local", "share", "pde", "npm", "node_modules", "pi-claude-bridge", "src", "index.ts")
}

// Builds a regent command with HOME set to home, and only home's
// .local/bin and the system folders on PATH.
func buildRegentCommand(home, regent string, args ...string) *exec.Cmd {
	command := exec.Command(regent, args...)
	command.Env = []string{
		"HOME=" + home,
		"PATH=" + filepath.Join(home, ".local", "bin") + ":/usr/bin:/bin",
	}
	return command
}

// Runs regent as buildRegentCommand builds it and returns its standard
// output.
func runRegent(home, regent string, args ...string) ([]byte, error) {
	return buildRegentCommand(home, regent, args...).Output()
}
