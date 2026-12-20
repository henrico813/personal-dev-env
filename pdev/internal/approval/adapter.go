package approval

import (
	"context"
	"encoding/json"
)

// Makes one approved change to a tool, such as GitHub. RunOnce calls it at
// most once per request, under the request lock.
type Runner interface {
	// The tool's name in approval-runs.log, such as "github".
	Tool() string
	// Never retries after a partial write. An error means the tool may have
	// changed, so RunOnce never runs the request again.
	Run(ctx context.Context, in RunInput) (RunResult, error)
}

// A Runner that can tell before a run starts that it cannot run, such as
// GitHub with no gh. RunOnce then keeps the request approved for a later call.
type readyChecker interface {
	CheckReady() error
}

// What a Runner gets for one approved request.
type RunInput struct {
	ID, Action, Directory string
	// The approved change. A Runner reads it and never the files the agent named.
	Payload json.RawMessage
}

// What a Runner reports after one run.
type RunResult struct {
	Exit int
	// Up to 64 KiB, clipped by the Runner.
	Output string
}
