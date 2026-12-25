package approval

import (
	"os"
	"os/exec"
	"path/filepath"
	"syscall"
)

// Starts the runner of one request, pde-gh or the request program, as in
// pde-gh --pde-runner ID.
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
// puts pde-gh and request beside pde-pr-approve, whatever PATH each had.
func FindSibling(name string) (string, error) {
	self, err := os.Executable()
	if err != nil {
		return "", err
	}
	return filepath.Join(filepath.Dir(self), name), nil
}

// Starts program as the runner of s and saves its PID into s. Callers hold
// the request lock.
func StartRunner(s Saved, program string) {
	shared := s.SharedFields()
	pid, err := StartDetached(program, RunnerFlag, shared.ID)
	if err != nil {
		return
	}
	shared.RunnerPID = pid
	// Like the phone question's PID, this is not a change of the request, so
	// it must not restart expiry.
	if err := SaveKeepingAge(s); err != nil {
		_ = syscall.Kill(-pid, syscall.SIGKILL)
		shared.RunnerPID = 0
	}
}

// Calls start when s has no live runner, such as one killed or lost on
// reboot, so a late approval still runs. Callers hold the request lock.
func EnsureRunner(s Saved, start func(Saved)) {
	pid := s.SharedFields().RunnerPID
	hasRunner := pid != 0
	if hasRunner && ProcessAlive(pid) {
		return
	}
	start(s)
}

// Starts program, the pde-pr-approve path, as the phone question of s unless the
// saved one still runs, and saves its PID in s. Callers hold the request lock.
func StartMoshi(s Saved, program string) {
	shared := s.SharedFields()
	if program == "" {
		return
	}
	hasQuestion := shared.MoshiPID != 0
	if hasQuestion && ProcessAlive(shared.MoshiPID) {
		return
	}
	pid, err := StartDetached(program, "--moshi-ask", shared.ID)
	if err != nil {
		return
	}
	shared.MoshiPID = pid
	// The new question replaces a failed one, so its reason no longer applies.
	shared.MoshiError = ""
	// Reruns check this PID before sending a question. If it cannot be saved,
	// stop the question, or a rerun would send a second one.
	if err := SaveKeepingAge(s); err != nil {
		StopGroup(pid)
		shared.MoshiPID = 0
	}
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
