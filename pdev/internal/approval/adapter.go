package approval

import (
	"context"
	"encoding/json"
)

// The tool name of the built-in GitHub runner. FindAdapter refuses it, so no
// registry file can take over GitHub requests.
const GitHubTool = "github"

// Makes one approved change to a tool, such as GitHub. RunApproved calls it at
// most once per request, under the request lock.
type Runner interface {
	// The tool's name in approval-runs.log, such as "github" or a registry
	// file's "tracker".
	Tool() string
	// A nonzero Exit is a result that RunApproved saves. An error means the tool
	// may have changed, so RunApproved never runs the request again.
	Run(ctx context.Context, in RunInput) (RunResult, error)
}

// A Runner that also turns an agent's request file into what the user
// approves. execAdapter is the only one.
type Adapter interface {
	Runner
	// Must not change the tool. It returns *Refusal for a request the agent
	// must fix, such as one with an unknown field.
	Prepare(ctx context.Context, action string, request []byte, requestDir string) (Prepared, error)
}

// What the user approves for one request.
type Prepared struct {
	// The frozen change. Run reads it and never the request file.
	Payload json.RawMessage
	Card    Card
}

// A request the agent must fix, with the reason, such as
// "color must be red or blue".
type Refusal struct{ Reason string }

func (r *Refusal) Error() string { return r.Reason }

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
