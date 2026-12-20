package approval

import (
	"context"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"
)

// An adapter program for tool "demo" that runs script with /bin/sh.
func writeProgram(t *testing.T, script string) execAdapter {
	t.Helper()
	program := filepath.Join(t.TempDir(), "demo-adapter")
	if err := os.WriteFile(program, []byte("#!/bin/sh\n"+script+"\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	return execAdapter{entry: RegistryEntry{Tool: "demo", Program: program}}
}

// pdev must save nothing from a reply it cannot trust. A reply that is too
// long or of another protocol must be an error, not a result or a refusal.
func TestExecAdapterRejectsBadReplies(t *testing.T) {
	cases := []struct {
		name   string
		script string
		want   string
	}{
		{
			name:   "refusal padded past 1 MiB",
			script: `printf '{"protocol": 1, "refused": "x"}'; head -c 1048576 /dev/zero | tr '\0' ' '`,
			want:   "over 1048576 bytes",
		},
		{
			name:   "unknown protocol",
			script: `echo '{"protocol": 2, "refused": "no"}'`,
			want:   "protocol 2",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			adapter := writeProgram(t, tc.script)

			_, err := adapter.Prepare(context.Background(), "add-rules", []byte(`{}`), t.TempDir())

			if err == nil || !strings.Contains(err.Error(), tc.want) {
				t.Errorf("Prepare() = %v, want an error with %q", err, tc.want)
			}
		})
	}
}

// Prepare is called under the request lock, so one that hangs must end at its
// limit, even when a child that left its process group holds the reply pipe.
// Otherwise every later request with that ID waits forever.
func TestExecAdapterTimesOut(t *testing.T) {
	adapter := writeProgram(t, "setsid sleep 10 2>/dev/null & sleep 10")
	prepareTimeout = 100 * time.Millisecond
	t.Cleanup(func() { prepareTimeout = 15 * time.Second })

	start := time.Now()
	_, err := adapter.Prepare(context.Background(), "add-rules", []byte(`{}`), t.TempDir())

	if err == nil || !strings.Contains(err.Error(), "no reply within") || time.Since(start) > 5*time.Second {
		t.Errorf("Prepare() = %v after %v, want a timeout well before the program ends", err, time.Since(start))
	}
}

// A child of a timed-out program may still be changing the tool. The timeout
// must stop the program's whole process group, so nothing runs on after pdev
// gives up.
func TestExecAdapterTimeoutStopsChildren(t *testing.T) {
	adapter := writeProgram(t, `sleep 30 & echo $! > "$0.pid"; wait`)
	prepareTimeout = 100 * time.Millisecond
	t.Cleanup(func() { prepareTimeout = 15 * time.Second })

	_, err := adapter.Prepare(context.Background(), "add-rules", []byte(`{}`), t.TempDir())

	data, readErr := os.ReadFile(adapter.entry.Program + ".pid")
	pid, atoiErr := strconv.Atoi(strings.TrimSpace(string(data)))
	if err == nil || readErr != nil || atoiErr != nil {
		t.Fatalf("Prepare() = %v, pid file %q (%v), want a timeout and the child's pid", err, data, readErr)
	}
	// A killed child stays a zombie until init reaps it, so allow a moment.
	deadline := time.Now().Add(2 * time.Second)
	for syscall.Kill(pid, 0) == nil {
		if time.Now().After(deadline) {
			t.Fatalf("child %d still runs after the timeout", pid)
		}
		time.Sleep(10 * time.Millisecond)
	}
}

// A run reply with no exit code says nothing about the change. It must be an
// error, or a broken adapter's run is saved as a success.
func TestExecAdapterRunRefusesMissingExit(t *testing.T) {
	adapter := writeProgram(t, `echo '{"protocol": 1, "output": "done"}'`)

	_, err := adapter.Run(context.Background(), RunInput{ID: "req1", Action: "add-rules", Directory: t.TempDir()})

	if err == nil {
		t.Error("Run() accepted a reply without exit")
	}
}

// An adapter's refusal is the agent's to fix, so it must reach the caller as
// *Refusal with the adapter's reason, not as a plain error.
func TestExecAdapterPassesRefusal(t *testing.T) {
	adapter := writeProgram(t, `echo '{"protocol": 1, "refused": "color must be red or blue"}'`)

	_, err := adapter.Prepare(context.Background(), "add-rules", []byte(`{"color": "green"}`), t.TempDir())

	var refusal *Refusal
	if !errors.As(err, &refusal) || refusal.Reason != "color must be red or blue" {
		t.Errorf("Prepare() = %v, want the adapter's refusal", err)
	}
}

// The program must get the registry's arguments as they are written. A shell
// would split an argument with a space or run text after a semicolon.
func TestExecAdapterStartsProgramWithoutShell(t *testing.T) {
	adapter := writeProgram(t, `printf '%s\n' "$@" > "$0.seen"; echo '{"protocol": 1, "refused": "seen"}'`)
	adapter.entry.Args = []string{"approval-adapter", "a b; touch made-by-shell"}
	dir := t.TempDir()

	_, err := adapter.Prepare(context.Background(), "add-rules", []byte(`{}`), dir)

	seen, readErr := os.ReadFile(adapter.entry.Program + ".seen")
	want := "approval-adapter\na b; touch made-by-shell\nprepare\n"
	if readErr != nil || string(seen) != want {
		t.Errorf("program saw %q (%v, %v), want arguments %q", seen, err, readErr, want)
	}
	if _, err := os.Stat(filepath.Join(dir, "made-by-shell")); err == nil {
		t.Error("a shell ran the text after the semicolon")
	}
}

// An adapter's output must not fill pdev's memory. exec copies the program's
// stdout with io.Copy, so the limit must hold when io.Copy fills the buffer.
func TestReplyBufferStopsGrowingPastLimit(t *testing.T) {
	zeros, err := os.Open("/dev/zero")
	if err != nil {
		t.Fatal(err)
	}
	defer zeros.Close()
	var stdout replyBuffer

	n, err := io.Copy(&stdout, io.LimitReader(zeros, 2*maxReply))

	if err != nil || n != 2*maxReply {
		t.Fatalf("io.Copy() = %d, %v, want all %d bytes taken", n, err, 2*maxReply)
	}
	if got := stdout.buf.Len(); got != maxReply+1 {
		t.Errorf("buffer kept %d bytes, want %d", got, maxReply+1)
	}
}
