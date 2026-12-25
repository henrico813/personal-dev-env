package cmd

import (
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"time"

	"pdev/internal/approval"
	"pdev/internal/terminal"
)

// The inbox sets this for a popup with no request, to show other machines.
const checkMachinesEnv = "PDE_CHECK_MACHINES"

// After an answer or dismissal, or once the shown request stops waiting,
// the popup moves to the oldest request still waiting. Without id, when the
// inbox sets PDE_CHECK_MACHINES, it shows where approvals wait on other
// machines.
func approvePopup(id string) int {
	if id == "" {
		if os.Getenv(checkMachinesEnv) != "1" {
			return 1
		}
		if terminal.ShowOtherMachines(popupIn, popupOut, otherMachineLines) != nil {
			return 1
		}
		return 0
	}
	s, err := approval.LoadSavedRequest(id)
	isMissing := err != nil
	if isMissing || !isAnswerable(s) {
		return 1
	}
	// Herdr refuses every other popup while this one is open and cannot say
	// where it is, so save its workspace for requests that cannot open their
	// own. Herdr gives a popup no HERDR_WORKSPACE_ID; the workspace it opened
	// in is workspace_id in HERDR_PLUGIN_CONTEXT_JSON.
	var context struct {
		Workspace string `json:"workspace_id"`
	}
	if json.Unmarshal([]byte(os.Getenv("HERDR_PLUGIN_CONTEXT_JSON")), &context) == nil && context.Workspace != "" {
		if approval.SavePopup(approval.Popup{PID: os.Getpid(), Workspace: context.Workspace}) == nil {
			defer approval.RemovePopup(os.Getpid())
		}
	}
	for {
		id = s.SharedFields().ID
		switch choice := popupAnswer(s, queuePosition(id), terminal.PopupSettle); choice {
		case approval.ChoiceYes, approval.ChoiceNo:
			if code := saveAnswer(id, choice); code != 0 {
				return code
			}
		case approval.ChoiceDismiss:
			dismissRequest(id)
		case approval.ChoiceGone:
			// Answered elsewhere or expired, so there is nothing to save.
		case approval.ChoiceFocus:
			focusRequest(s)
			return 0
		default:
			// Closing the popup is not an answer.
			return 0
		}
		next := approval.ListQueue(false)
		if len(next) == 0 {
			return 0
		}
		s = next[0]
	}
}

// Counts only requests the popup will visit; a dismissed request opened from
// the inbox counts as first.
func queuePosition(id string) string {
	queue := approval.ListQueue(false)
	for i, s := range queue {
		if s.SharedFields().ID == id {
			return fmt.Sprintf("%d of %d", i+1, len(queue))
		}
	}
	return fmt.Sprintf("1 of %d", len(queue)+1)
}

// A dismissed request stays pending but no longer opens on its own; the inbox
// still lists it. Dismissing is not an answer, so it keeps the request's age;
// otherwise dismissing and reopening it could keep it waiting past four hours.
func dismissRequest(id string) {
	lockFile, err := approval.Lock(id)
	if err != nil {
		return
	}
	defer lockFile.Close()
	s, err := approval.LoadSavedRequest(id)
	isMissing := err != nil
	if isMissing || !isPending(s) {
		return
	}
	s.SharedFields().Dismissed = true
	if approval.SaveKeepingAge(s) == nil {
		clearPaneMarker(s)
	}
}

// Tests point these at a pseudo-terminal.
var popupIn, popupOut = os.Stdin, os.Stdout

// A terminal error closes the popup without an answer; the request keeps
// waiting for one on the phone or in a terminal.
func popupAnswer(s approval.Saved, queue string, settle time.Duration) string {
	stillWaiting := func() bool {
		current, err := approval.LoadSavedRequest(s.SharedFields().ID)
		if err != nil {
			return false
		}
		return isAnswerable(current)
	}
	choice, err := terminal.AskPopup(popupIn, popupOut, s, queue, settle, stillWaiting)
	if err != nil {
		return ""
	}
	return choice
}

// Opens the popup on the oldest pending request, including dismissed ones.
// With none here and a saved Herdr machine, the popup says where requests
// wait on other machines; those are answered there.
// When the popup does not open, stderr and a notification say why and the
// inbox exits 1, after moving to the open popup if it saved its workspace.
func openInbox() int {
	pending := approval.ListQueue(true)
	var err error
	switch {
	case len(pending) > 0:
		err = openApproval(pending[0].SharedFields().ID)
	case len(savedMachines()) > 0:
		err = openPopup("inbox", map[string]string{checkMachinesEnv: "1"})
	default:
		// The key otherwise seems to do nothing.
		runInboxHerdr("notification", "show", "Approval", "--body", "No approvals waiting")
		return 0
	}
	if err == nil {
		return 0
	}
	// Herdr keeps stderr in herdr plugin log list, so the reason shows even
	// when herdr cannot be run to show the notification.
	fmt.Fprintf(stderr, "pde-pr-approve: cannot open the approval popup: %v\n", err)
	body, workspace := popupFailure(err)
	if workspace != "" {
		runInboxHerdr("workspace", "focus", workspace)
	}
	runInboxHerdr("notification", "show", "Approval", "--body", body)
	return 1
}

// runInboxHerdr runs a herdr command, such as notification show, and
// writes its failure to stderr.
func runInboxHerdr(args ...string) {
	if err := exec.Command(herdrPath(), args...).Run(); err != nil {
		fmt.Fprintf(stderr, "pde-pr-approve: herdr %s %s: %v\n", args[0], args[1], err)
	}
}
