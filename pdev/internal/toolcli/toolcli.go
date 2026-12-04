package toolcli

import (
	"encoding/json"
	"fmt"
	"io"
)

// Exit codes of every dev-helpers tool.
const (
	ExitOK        = 0 // Done, or the check passed.
	ExitNo        = 1 // The tool worked and its answer is no.
	ExitUsage     = 2 // The command line must change.
	ExitCannotRun = 3 // The tool could not do its job.
)

type ErrorCode string

// Usage and BadInput exit with ExitUsage, the others with ExitCannotRun.
const (
	CodeUsage     ErrorCode = "usage" // An unknown flag or a wrong argument count.
	CodeBadInput  ErrorCode = "bad_input"
	CodeBadConfig ErrorCode = "bad_config" // A setting the tool reads is broken.
	CodeCannotRun ErrorCode = "cannot_run" // A program or file the tool needs failed.
)

// A run that ended before the tool could answer. Its fields are the error
// object of the JSON output, as planner --json-errors prints it.
type Failure struct {
	Code         ErrorCode `json:"code"`
	Message      string    `json:"message"`
	RecoveryHint string    `json:"recovery_hint,omitempty"`
}

// Returns ExitUsage for a usage or bad input failure, and ExitCannotRun for
// any other.
func (f *Failure) ExitCode() int {
	if f.Code == CodeUsage || f.Code == CodeBadInput {
		return ExitUsage
	}
	return ExitCannotRun
}

// Writes each line to w after the tool's name, such as `pde-check-branch: refused`.
func PrintError(w io.Writer, tool string, lines ...string) {
	for _, line := range lines {
		fmt.Fprintf(w, "%s: %s\n", tool, line)
	}
}

func PrintFailure(w io.Writer, tool string, failure *Failure) {
	PrintError(w, tool, failure.Message)
	if failure.RecoveryHint != "" {
		PrintError(w, tool, failure.RecoveryHint)
	}
}

// Reports whether --json comes before any "--" in args. A tool asks this
// before it parses its flags, so a usage error still prints JSON.
func WantsJSON(args []string) bool {
	for _, arg := range args {
		if arg == "--" {
			return false
		}
		if arg == "--json" || arg == "-json" {
			return true
		}
	}
	return false
}

type report struct {
	Tool   string   `json:"tool"`
	Exit   int      `json:"exit"`
	OK     bool     `json:"ok"`
	Result any      `json:"result"`
	Error  *Failure `json:"error"`
}

// Prints the one JSON line that --json promises on every exit. Pass a nil
// result with a failure, and a nil failure with a result.
func WriteReport(w io.Writer, tool string, exit int, result any, failure *Failure) error {
	data, err := json.Marshal(report{
		Tool:   tool,
		Exit:   exit,
		OK:     exit == ExitOK,
		Result: result,
		Error:  failure,
	})
	if err != nil {
		return err
	}
	_, err = fmt.Fprintf(w, "%s\n", data)
	return err
}
