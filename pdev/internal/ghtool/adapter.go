package ghtool

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"

	"pdev/internal/approval"
)

// The registry's built-in entry for GitHub names this tool and pde-gh.
const toolName = "github"

// The approval adapter for gh pr commands, built into pde-gh. gh is the one
// found on PATH; the detached runner leaves it empty and uses the gh saved
// with the request, since its own PATH may lack gh.
type githubAdapter struct{ gh string }

// One gh pr command as the user approved it, saved as the payload of its
// approval record. The hub and pde-sweep read args, repo, title and pr_title
// from the payload, so those JSON keys must stay.
type approvedCommand struct {
	// The gh command as the agent made it.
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

func (g githubAdapter) Tool() string { return toolName }

// Looks up what the approver needs to see and refuses a merge or a create
// that would break a stack. request is a Request as JSON.
func (g githubAdapter) PrepareRequest(_ context.Context, action string, request []byte, requestDir string) (approval.Prepared, error) {
	var req Request
	if err := json.Unmarshal(request, &req); err != nil {
		return approval.Prepared{}, err
	}
	req.Directory = requestDir
	// The approval text shows the ID, so it is made as LoadOrCreateRecord makes it.
	req.ID = approval.BuildRecordID(toolName, action, request, requestDir)
	if req.Repo == "" {
		// Looked up only after the ID is made, so a failed lookup on a rerun
		// still finds the same request.
		req.Repo = ghLookup(g.gh, req.Directory, "repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner")
	}
	if err := checkStackOrder(g.gh, req); err != nil {
		return approval.Prepared{}, err
	}
	text, fetchedTitle, err := approvalText(g.gh, req)
	if err != nil {
		return approval.Prepared{}, err
	}
	approved := approvedCommand{
		Args:         req.Args,
		Title:        req.Title,
		Body:         req.Body,
		BodyFile:     req.BodyFile,
		ApprovalText: text,
		GH:           g.gh,
		Repo:         req.Repo,
		PRTitle:      currentTitle(g.gh, req, fetchedTitle),
		Directory:    requestDir,
	}
	payload, err := json.Marshal(approved)
	if err != nil {
		return approval.Prepared{}, err
	}
	return approval.Prepared{Payload: payload, Card: buildPRCard(approved)}, nil
}

// A gh that moved, such as on an upgrade, keeps the request approved, so a
// rerun that finds gh again can still run it. A payload that is not a gh pr
// command, or an Action other than its subcommand, is refused before a run is
// logged.
func (g githubAdapter) CheckReady(in approval.RunInput) error {
	approved, err := decodeApprovedCommand(in)
	if err != nil {
		return err
	}
	if !approval.IsExecutable(g.pickGH(approved)) {
		return errors.New("cannot find gh")
	}
	if len(approved.Args) < 2 {
		return errors.New("saved request holds no gh pr command")
	}
	if in.Action != approved.Args[1] {
		return fmt.Errorf("saved action %q is not the gh subcommand %q", in.Action, approved.Args[1])
	}
	return nil
}

// Runs the approved command, or a merge with its stack steps. Every result is
// marked Unchanged, even though a failed gh may have changed GitHub, so
// --retry may still ask the user again after a failure.
func (g githubAdapter) Run(_ context.Context, in approval.RunInput) (approval.RunResult, error) {
	approved, err := decodeApprovedCommand(in)
	if err != nil {
		return approval.RunResult{}, err
	}
	gh := g.pickGH(approved)
	capture := &limitedBuffer{}
	var exit int
	if in.Action == "merge" {
		exit = runMerge(approved, gh, capture)
	} else {
		exit = runApproved(approved, gh, capture)
	}
	return approval.RunResult{Exit: exit, Output: capture.String(), Unchanged: true}, nil
}

func (g githubAdapter) pickGH(approved approvedCommand) string {
	if g.gh != "" {
		return g.gh
	}
	return approved.GH
}

// Reads the approved command from a run's payload, with the record's folder.
func decodeApprovedCommand(in approval.RunInput) (approvedCommand, error) {
	var approved approvedCommand
	if err := json.Unmarshal(in.Payload, &approved); err != nil {
		return approvedCommand{}, fmt.Errorf("saved request is not a gh pr command: %w", err)
	}
	approved.Directory = in.Directory
	return approved, nil
}
