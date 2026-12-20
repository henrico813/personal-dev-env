package approval

import (
	"context"
	"encoding/json"
)

// Makes one approved change to a tool, such as GitHub. RunApproved calls it at
// most once per request, under the request lock.
type Runner interface {
	// The tool's name in approval-runs.log, such as "github".
	Tool() string
	// A nonzero Exit is a result that RunApproved saves. An error means the tool
	// may have changed, so RunApproved never runs the request again.
	Run(ctx context.Context, in RunInput) (RunResult, error)
}

// A Runner that can tell before a run starts that it cannot run, such as
// GitHub with no gh. RunApproved then keeps the request approved for a later
// call.
type readyChecker interface {
	CheckReady() error
}

// What a Runner gets for one approved request.
type RunInput struct {
	ID string
	// The request's subcommand, such as "merge".
	Action string
	// The folder the agent made the request in.
	Directory string
	// The approved change. A Runner reads it and never the files the agent named.
	Payload json.RawMessage
}

// What a Runner reports after one run.
type RunResult struct {
	Exit int
	// What the Runner kept of the tool's output. githubRunner keeps the first
	// 64 KiB.
	Output string
}
