package ghtool

import (
	"encoding/json"
	"errors"
	"fmt"
	"io"

	"pdev/internal/approval"
)

// The name pde-gh-write files its requests under, which a registry file
// must give to pde-gh.
const toolName = "github"

// The first argument that starts pde-gh as an adapter program, as the
// registry file's args name it.
const adapterMode = "approval-adapter"

// The protocol of the messages serveAdapter reads and writes.
const adapterProtocol = 1

// One gh pr command as the user approved it, saved as the payload of its
// approval record. Changing a JSON tag drops that field from requests an
// older build saved.
type approvedCommand struct {
	// The gh command as it was filed, with the pull request's number.
	Args         []string `json:"args"`
	Title        string   `json:"title"`
	Body         string   `json:"body"`
	BodyFile     bool     `json:"body_file"`
	ApprovalText string   `json:"approval_text"`
	// The real gh found when the request was made.
	GH string `json:"gh,omitempty"`

	// Context shown to the approver.
	Repo    string `json:"repo,omitempty"`
	PRTitle string `json:"pr_title,omitempty"` // Looked up when the request sets no title.

	// The folder the agent made the request in, which the record saves.
	Directory string `json:"-"`
}

// What pde-gh-write files for one gh pr command, and so the input of a
// prepare message. Any program may file it, so prepareRequest works out
// everything it shows and saves from these two fields.
type filedCommand struct {
	// The gh command, with the pull request's number and each body file
	// given as "-".
	Args []string `json:"args"`
	// The text gh reads on standard input for the body file "-".
	Body string `json:"body"`
}

// What pdev sends on standard input. A prepare message holds Input, and a run
// message holds Payload.
type adapterMessage struct {
	Action    string          `json:"action"`
	Directory string          `json:"directory"`
	RequestID string          `json:"request_id"`
	Input     json.RawMessage `json:"input"`
	Payload   json.RawMessage `json:"payload"`
}

// The reply to a prepare message, either what the user approves or why the
// agent must change the request.
type prepareReply struct {
	Protocol int             `json:"protocol"`
	Payload  json.RawMessage `json:"payload,omitempty"`
	Card     *approval.Card  `json:"card,omitempty"`
	Refused  string          `json:"refused,omitempty"`
}

// The reply to a run message.
type runReply struct {
	Protocol int `json:"protocol"`
	approval.RunResult
}

// Runs pde-gh approval-adapter VERB as the adapter program of the registry,
// with one JSON message on in and one reply on out. A nonzero exit means no
// reply was written, which pdev reports as a failed adapter.
func serveAdapter(args []string, in io.Reader, out io.Writer) int {
	if len(args) != 1 {
		fmt.Fprintf(stderr, "pde-gh: usage: pde-gh %s prepare|run\n", adapterMode)
		return exitRejected
	}
	var message adapterMessage
	if err := json.NewDecoder(in).Decode(&message); err != nil {
		fmt.Fprintf(stderr, "pde-gh: the %s message is not JSON: %v\n", args[0], err)
		return exitFailed
	}
	var reply any
	switch args[0] {
	case "prepare":
		prepared, err := prepareRequest(message)
		if err != nil {
			fmt.Fprintf(stderr, "pde-gh: %v\n", err)
			return exitFailed
		}
		reply = prepared
	case "run":
		reply = runReply{Protocol: adapterProtocol, RunResult: runPayload(message)}
	default:
		fmt.Fprintf(stderr, "pde-gh: usage: pde-gh %s prepare|run\n", adapterMode)
		return exitRejected
	}
	if err := json.NewEncoder(out).Encode(reply); err != nil {
		fmt.Fprintf(stderr, "pde-gh: %v\n", err)
		return exitFailed
	}
	return 0
}

// Looks up what the approver needs to see and never changes GitHub. It refuses
// what pde-gh-write and the checkout's ci/scan refuse, a command that names no
// pull request by number, options the popup cannot show, and a merge or a
// create that would break a stack.
func prepareRequest(message adapterMessage) (prepareReply, error) {
	gh := findRealGH()
	if gh == "" {
		return prepareReply{}, errors.New("cannot find the real gh executable")
	}
	var filed filedCommand
	if err := json.Unmarshal(message.Input, &filed); err != nil {
		return prepareReply{}, err
	}
	req, err := parseFiledCommand(filed)
	if err != nil {
		return prepareReply{Protocol: adapterProtocol, Refused: err.Error()}, nil
	}
	// run picks a merge by the action, so the record must hold the command's own.
	if message.Action != req.Operation {
		reason := fmt.Sprintf("the action %q is not the gh pr subcommand %q", message.Action, req.Operation)
		return prepareReply{Protocol: adapterProtocol, Refused: reason}, nil
	}
	if err := checkTargetIsNumber(req); err != nil {
		return replyToFailedCheck(err)
	}
	req.Directory = message.Directory
	// The approval text shows the ID the record will get.
	req.ID = message.RequestID
	if err := scanPublicText(req); err != nil {
		return replyToFailedCheck(err)
	}
	if req.Repo == "" {
		// This lookup can fail, so its answer is saved in the payload and
		// left out of the request ID.
		req.Repo = ghLookup(gh, req.Directory, "repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner")
	}
	if err := checkStackOrder(gh, req, viewMergeTarget(gh, req)); err != nil {
		return replyToFailedCheck(err)
	}
	text, fetchedTitle, err := approvalText(gh, req)
	if err != nil {
		return prepareReply{}, err
	}
	approved := approvedCommand{
		Args:         req.Args,
		Title:        req.Title,
		Body:         req.Body,
		BodyFile:     req.BodyFile,
		ApprovalText: text,
		GH:           gh,
		Repo:         req.Repo,
		PRTitle:      currentTitle(gh, req, fetchedTitle),
		Directory:    message.Directory,
	}
	if err := checkOptionsFit(approved); err != nil {
		return replyToFailedCheck(err)
	}
	card := buildPRCard(approved)
	payload, err := json.Marshal(approved)
	if err != nil {
		return prepareReply{}, err
	}
	return prepareReply{Protocol: adapterProtocol, Payload: payload, Card: &card}, nil
}

// Reads a filed command with the rules of Parse, so the title, the body and
// the command line shown are the ones gh gets. It reads no file, since the
// program that filed the command read each body file in its own folder.
func parseFiledCommand(filed filedCommand) (Request, error) {
	return parseWithBody(filed.Args, func(path string) ([]byte, error) {
		if path != "-" {
			return nil, fmt.Errorf(`a filed command must give its body file as "-" and the text as body, not the path %s`, path)
		}
		return []byte(filed.Body), nil
	})
}

// Turns a *approval.Refusal into the reply that tells the agent what to fix,
// and passes any other error on.
func replyToFailedCheck(err error) (prepareReply, error) {
	var refusal *approval.Refusal
	if errors.As(err, &refusal) {
		return prepareReply{Protocol: adapterProtocol, Refused: refusal.Reason}, nil
	}
	return prepareReply{}, err
}

// Runs the approved command, or a merge with its stack steps. Every result is
// marked Unchanged, even though a failed gh may have changed GitHub, so
// --retry may still ask the user again after a failure.
func runPayload(message adapterMessage) approval.RunResult {
	approved, gh, err := readRunnableCommand(message)
	if err != nil {
		output := fmt.Sprintf("pde-gh-write: did not run gh: %v\n", err)
		return approval.RunResult{Exit: exitFailed, Output: output, Unchanged: true}
	}
	capture := &limitedBuffer{}
	var exit int
	if message.Action == "merge" {
		exit = runMerge(approved, gh, capture)
	} else {
		exit = runApproved(approved, gh, capture)
	}
	return approval.RunResult{Exit: exit, Output: capture.String(), Unchanged: true}
}

// Returns the approved command of a run message and the gh to run it with.
// It refuses a payload that is not a gh pr command, an action other than
// the command's subcommand, and a gh that is gone.
func readRunnableCommand(message adapterMessage) (approvedCommand, string, error) {
	var approved approvedCommand
	if err := json.Unmarshal(message.Payload, &approved); err != nil {
		return approvedCommand{}, "", fmt.Errorf("saved request is not a gh pr command: %w", err)
	}
	approved.Directory = message.Directory
	if !isPRCommand(approved.Args) {
		return approvedCommand{}, "", errors.New("saved request holds no gh pr command")
	}
	// run picks a merge by the action, so the two must name the same command.
	if message.Action != approved.Args[1] {
		return approvedCommand{}, "", fmt.Errorf("saved action %q is not the gh subcommand %q", message.Action, approved.Args[1])
	}
	gh := pickGH(approved)
	if !approval.IsExecutable(gh) {
		return approvedCommand{}, "", errors.New("cannot find gh")
	}
	return approved, gh, nil
}

// Reports whether args start with pr and a subcommand, as every command
// pde-gh-write files does.
func isPRCommand(args []string) bool {
	return len(args) >= 2 && args[0] == "pr"
}

// Returns the gh on PATH, or the one saved with the request. The detached
// runner may have a PATH without gh, and a saved gh may have moved in an
// upgrade.
func pickGH(approved approvedCommand) string {
	if gh := findRealGH(); gh != "" {
		return gh
	}
	return approved.GH
}
