package approval

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"time"
)

// Starts pde-pr-approve as the approval popup, as the Herdr plugin manifest
// runs it.
const PopupFlag = "--herdr-popup"

type Popup struct {
	PID       int    `json:"pid"`
	Workspace string `json:"workspace_id"` // Herdr workspace ID, such as "w1G".
	Name      string `json:"name,omitempty"`
}

// The name does not end in .json, so the queue never reads it as a request.
func popupPath() string {
	return filepath.Join(stateDir(), "open-popup")
}

// SavePopup refuses to overwrite another still-live process's record, so a
// second, short-lived --herdr-popup process cannot clobber the marker for a
// popup that is still open under a different PID.
func SavePopup(popup Popup) error {
	if existing, err := LoadPopup(); err == nil && existing.PID != popup.PID && ProcessAlive(existing.PID) {
		return fmt.Errorf("popup already open for pid %d", existing.PID)
	}
	if err := os.MkdirAll(stateDir(), 0o700); err != nil {
		return err
	}
	data, err := json.Marshal(popup)
	if err != nil {
		return err
	}
	return os.WriteFile(popupPath(), data, 0o600)
}

// LoadPopup returns the saved popup. A popup that was killed leaves its file
// behind, so check that its process is running before trusting it.
func LoadPopup() (Popup, error) {
	var popup Popup
	data, err := os.ReadFile(popupPath())
	if err != nil {
		return popup, err
	}
	err = json.Unmarshal(data, &popup)
	return popup, err
}

// RemovePopup clears the marker only when it still names pid. A second,
// short-lived --herdr-popup process must not erase the marker for a popup
// still open under a different PID.
func RemovePopup(pid int) {
	popup, err := LoadPopup()
	if err != nil || popup.PID != pid {
		return
	}
	_ = os.Remove(popupPath())
}

// Reports whether popup names a running approval popup. Other tools, such as
// comment review, save a name, and a dead popup's PID can be reused, so the
// process's own arguments decide.
func IsApprovalPopup(popup Popup) bool {
	if popup.Name != "" || popup.PID <= 0 {
		return false
	}
	cmdline, err := os.ReadFile(fmt.Sprintf("/proc/%d/cmdline", popup.PID))
	if err != nil {
		return false
	}
	return slices.Contains(strings.Split(string(cmdline), "\x00"), PopupFlag)
}

// Ends an approval popup, waits up to wait for it to exit and reports whether
// it did. Closing is not an answer, so the requests it showed
// stay pending.
func ClosePopup(popup Popup, wait time.Duration) bool {
	if !IsApprovalPopup(popup) {
		return false
	}
	if syscall.Kill(popup.PID, syscall.SIGTERM) != nil {
		return false
	}
	deadline := time.Now().Add(wait)
	for IsApprovalPopup(popup) {
		if time.Now().After(deadline) {
			return false
		}
		time.Sleep(20 * time.Millisecond)
	}
	// SIGTERM skips the popup's own removal, and a kept marker would stop the
	// new popup from saving its own.
	RemovePopup(popup.PID)
	return true
}
