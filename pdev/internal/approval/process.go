package approval

import (
	"os"
	"os/exec"
	"path/filepath"
	"syscall"
)

// Starts pde-pr-approve as the runner of one request, as in
// pde-pr-approve --pde-runner ID.
const RunnerFlag = "--pde-runner"

// Reports whether a process with this PID exists.
func ProcessAlive(pid int) bool { return syscall.Kill(pid, 0) == nil }

// Ends a program that StartDetached started, with its children. It runs in
// its own session, so its PID is also its process group ID.
func StopGroup(pid int) {
	if pid > 0 && ProcessAlive(pid) {
		_ = syscall.Kill(-pid, syscall.SIGTERM)
	}
}

// Starts program in its own session without waiting for it. The tool that
// ran an agent's command stops its process group when it ends, and the
// runner and phone question must outlive that, since answers come hours later.
func StartDetached(program string, args ...string) (int, error) {
	cmd := exec.Command(program, args...)
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
	if err := cmd.Start(); err != nil {
		return 0, err
	}
	return cmd.Process.Pid, nil
}

// Returns the path of name in this program's folder, where the installer
// puts every pdev program, whatever PATH this one was given.
func FindSibling(name string) (string, error) {
	self, err := os.Executable()
	if err != nil {
		return "", err
	}
	return filepath.Join(filepath.Dir(self), name), nil
}

// Returns the path of the pde-pr-approve installed beside this program, or ""
// when it cannot be found, which starts nothing. It shows the Herdr popup,
// asks on the phone and runs a request approved late, for every tool.
func FindApproveProgram() string {
	path, err := FindSibling("pde-pr-approve")
	if err != nil {
		return ""
	}
	return path
}

// Starts program, the pde-pr-approve path, as the runner of rec and saves its
// PID into rec, or starts nothing when program is empty. Callers hold the
// request lock.
func StartRunner(rec *Record, program string) {
	if program == "" {
		return
	}
	pid, err := StartDetached(program, RunnerFlag, rec.ID)
	if err != nil {
		return
	}
	rec.RunnerPID = pid
	// Like the phone question's PID, this is not a change of the request, so
	// it must not restart expiry.
	if err := SaveKeepingAge(rec); err != nil {
		_ = syscall.Kill(-pid, syscall.SIGKILL)
		rec.RunnerPID = 0
	}
}

// Calls start when rec has no live runner, such as one killed or lost on
// reboot, so a late approval still runs. Callers hold the request lock.
func EnsureRunner(rec *Record, start func(*Record)) {
	hasRunner := rec.RunnerPID != 0
	if hasRunner && ProcessAlive(rec.RunnerPID) {
		return
	}
	start(rec)
}

// Starts program, the pde-pr-approve path, as the phone question of rec unless
// the saved one still runs, and saves its PID in rec. Callers hold the request
// lock.
func StartMoshi(rec *Record, program string) {
	if program == "" {
		return
	}
	hasQuestion := rec.MoshiPID != 0
	if hasQuestion && ProcessAlive(rec.MoshiPID) {
		return
	}
	pid, err := StartDetached(program, "--moshi-ask", rec.ID)
	if err != nil {
		return
	}
	rec.MoshiPID = pid
	// The new question replaces a failed one, so its reason no longer applies.
	rec.MoshiError = ""
	// Reruns check this PID before sending a question. If it cannot be saved,
	// stop the question, or a rerun would send a second one.
	if err := SaveKeepingAge(rec); err != nil {
		StopGroup(pid)
		rec.MoshiPID = 0
	}
}

// What StartWaitingPrograms found, so each tool can word its own message to
// the agent.
type WaitingStart int

const (
	// The request already waited, or was answered before the lock was taken.
	WaitingAlready WaitingStart = iota
	// No runner had started, so this is the first call or the runner failed
	// to start.
	WaitingNew
	// The user had dismissed the request in the Herdr popup, and a rerun is
	// all the agent can do, so it is back in the popup queue.
	WaitingRequeued
)

// Starts what pending request id waits on, under the request lock. That is
// the Herdr popup, the phone question and the runner that startRunner starts.
func StartWaitingPrograms(id, approveProgram string, startRunner func(*Record)) (WaitingStart, error) {
	lock, err := Lock(id)
	if err != nil {
		return WaitingAlready, err
	}
	defer lock.Close()
	rec, err := LoadRecord(id)
	if err != nil {
		return WaitingAlready, err
	}
	if rec.State != StatePending {
		return WaitingAlready, nil
	}
	start := WaitingAlready
	switch {
	case rec.Dismissed:
		start = WaitingRequeued
		rec.Dismissed = false
		// Like dismissing, this keeps the request's age.
		if err := SaveKeepingAge(rec); err != nil {
			return WaitingAlready, err
		}
		StartHerdrNotify(id, approveProgram)
	case rec.RunnerPID == 0:
		start = WaitingNew
		// pde-pr-approve finds the agent's Herdr pane and opens the popup.
		if os.Getenv("HERDR_ENV") == "1" {
			StartHerdrNotify(id, approveProgram)
		}
	}
	// The user cannot answer a phone notice, so only PhoneAsk gets a phone
	// question. StartMoshi does nothing while an earlier question still runs.
	if rec.Card.Phone == PhoneAsk {
		StartMoshi(rec, approveProgram)
	}
	// StartRunner saves rec, so it needs the question's PID that StartMoshi saved.
	EnsureRunner(rec, startRunner)
	return start, nil
}

// Starts program, the pde-pr-approve path, to open the Herdr popup for a
// pending request id, or to clear its sidebar marker once it stops waiting.
// It runs detached, so a slow Herdr cannot delay the wait.
func StartHerdrNotify(id, program string) {
	if program != "" {
		_, _ = StartDetached(program, "--herdr-notify", id)
	}
}

// Reports whether path is a file, not a folder, with any execute bit set.
func IsExecutable(path string) bool {
	info, err := os.Stat(path)
	return err == nil && !info.IsDir() && info.Mode()&0o111 != 0
}
