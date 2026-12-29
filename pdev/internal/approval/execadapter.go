package approval

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"slices"
	"syscall"
	"time"
)

// The adapter program protocol. callProgram refuses a reply over maxReply
// bytes, and Run keeps at most maxRunOutput bytes of the tool's output.
const (
	protocolVersion = 1
	maxReply        = 1 << 20
	maxRunOutput    = 64 << 10
)

// Variables only so tests can shorten them.
var (
	prepareTimeout = 15 * time.Second
	runTimeout     = 10 * time.Minute
)

// Runs a registered adapter program with an argument list, never a shell, in
// the request's directory. Each call sends one JSON object on stdin and reads
// one from stdout.
type execAdapter struct {
	entry RegistryEntry
}

func (a execAdapter) Tool() string { return a.entry.Tool }

// Runs the program with "prepare" after its registry arguments. A program that
// fails, times out or replies badly is an error the agent cannot fix, unlike a
// *Refusal.
func (a execAdapter) PrepareRequest(ctx context.Context, action string, request []byte, requestDir string) (Prepared, error) {
	if !json.Valid(request) {
		return Prepared{}, &Refusal{Reason: "the request file is not JSON"}
	}
	message := map[string]any{
		"protocol":  protocolVersion,
		"tool":      a.entry.Tool,
		"action":    action,
		"directory": requestDir,
		// The ID the record will get, so the program can show it to the user.
		"request_id": BuildRecordID(a.entry.Tool, action, request, requestDir),
		"input":      json.RawMessage(request),
	}
	var reply struct {
		Payload json.RawMessage `json:"payload"`
		Card    Card            `json:"card"`
		Refused string          `json:"refused"`
	}
	if err := a.callProgram(ctx, "prepare", requestDir, prepareTimeout, message, &reply); err != nil {
		return Prepared{}, err
	}
	if reply.Refused != "" {
		return Prepared{}, &Refusal{Reason: reply.Refused}
	}
	return Prepared{Payload: reply.Payload, Card: reply.Card}, nil
}

// Runs the program with "run" after its registry arguments. A timeout or a
// bad reply is an error, so RunApproved saves the request as interrupted and
// never runs it again.
func (a execAdapter) Run(ctx context.Context, in RunInput) (RunResult, error) {
	message := map[string]any{
		"protocol":   protocolVersion,
		"tool":       a.entry.Tool,
		"action":     in.Action,
		"directory":  in.Directory,
		"request_id": in.ID,
		"payload":    in.Payload,
	}
	// Exit is a pointer here, so a reply without it is an error, not exit 0.
	var reply struct {
		RunResult
		Exit *int `json:"exit"`
	}
	if err := a.callProgram(ctx, "run", in.Directory, runTimeout, message, &reply); err != nil {
		return RunResult{}, err
	}
	if reply.Exit == nil {
		return RunResult{}, fmt.Errorf("%s adapter run replied without exit", a.entry.Tool)
	}
	result := reply.RunResult
	result.Exit = *reply.Exit
	result.Output = result.Output[:min(len(result.Output), maxRunOutput)]
	return result, nil
}

// Starts the program with verb after its registry arguments, sends it message
// and decodes its reply into reply. The program's process group is killed
// when limit passes.
func (a execAdapter) callProgram(ctx context.Context, verb, dir string, limit time.Duration, message, reply any) error {
	ctx, cancel := context.WithTimeout(ctx, limit)
	defer cancel()
	stdin, err := json.Marshal(message)
	if err != nil {
		return err
	}
	cmd := exec.CommandContext(ctx, a.entry.Program, append(slices.Clone(a.entry.Args), verb)...)
	cmd.Dir = dir
	cmd.Stdin = bytes.NewReader(stdin)
	cmd.Stderr = os.Stderr
	// Kill the program's children too, so none changes the tool or holds
	// pdev's stderr after the limit.
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	cmd.Cancel = func() error { return syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL) }
	// A child that left the process group may hold stdout open after the kill.
	cmd.WaitDelay = time.Second
	var stdout replyBuffer
	cmd.Stdout = &stdout
	name := a.entry.Tool + " adapter " + verb
	if err := cmd.Run(); err != nil {
		if errors.Is(ctx.Err(), context.DeadlineExceeded) {
			return fmt.Errorf("%s gave no reply within %v", name, limit)
		}
		return fmt.Errorf("%s failed (%w)", name, err)
	}
	if stdout.buf.Len() > maxReply {
		return fmt.Errorf("%s replied with over %d bytes", name, maxReply)
	}
	var head struct {
		Protocol int `json:"protocol"`
	}
	if err := json.Unmarshal(stdout.buf.Bytes(), &head); err != nil {
		return fmt.Errorf("%s replied with text that is not JSON (%w)", name, err)
	}
	if head.Protocol != protocolVersion {
		return fmt.Errorf("%s replied with protocol %d, not %d", name, head.Protocol, protocolVersion)
	}
	if err := json.Unmarshal(stdout.buf.Bytes(), reply); err != nil {
		return fmt.Errorf("%s replied with JSON pdev cannot read (%w)", name, err)
	}
	return nil
}

// Keeps at most one byte past maxReply, so callProgram can tell a reply is too
// long. An embedded buffer would let io.Copy use ReadFrom and skip the limit.
type replyBuffer struct {
	buf bytes.Buffer
}

// Reports every byte as written, so exec keeps reading and the program never
// writes to a closed pipe.
func (b *replyBuffer) Write(p []byte) (int, error) {
	_, _ = b.buf.Write(p[:min(len(p), max(0, maxReply+1-b.buf.Len()))])
	return len(p), nil
}
