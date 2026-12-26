package approval

import (
	"context"
	"encoding/json"
)

// Makes one approved change to a tool, such as a tracker. RunApproved calls it at
// most once per request, under the request lock.
type Runner interface {
	// The tool's name in its registry file and in approval-runs.log, such as
	// "github" or "tracker".
	Tool() string
	// An error, or a nonzero Exit without Unchanged, means the tool may have
	// changed, so RunApproved never runs the request again.
	Run(ctx context.Context, in RunInput) (RunResult, error)
}

// A Runner that also turns an agent's request into what the user approves.
// FindAdapter returns the only one, which starts the tool's registered program.
type Adapter interface {
	Runner
	// Must not change the tool. It returns *Refusal for a request the agent
	// must fix, such as one with an unknown field.
	PrepareRequest(ctx context.Context, action string, request []byte, requestDir string) (Prepared, error)
}

// What the user approves. Run reads Payload and never the request file.
type Prepared struct {
	Payload json.RawMessage
	Card    Card
}

// A request the agent must fix, with the reason, such as
// "color must be red or blue".
type Refusal struct{ Reason string }

func (r *Refusal) Error() string { return r.Reason }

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

// What a Runner reports after one run. The JSON keys are those of an
// adapter program's run reply.
type RunResult struct {
	Exit int `json:"exit"`
	// What the Runner kept of the tool's output, at most 64 KiB.
	Output string `json:"output"`
	Key    string `json:"key"` // What the change made or touched, such as "app-31".
	URL    string `json:"url"`
	// The adapter read the change back and it matches.
	Verified bool `json:"verified"`
	// With a nonzero Exit, the adapter reports that the tool did not change.
	Unchanged bool `json:"unchanged"`
}
