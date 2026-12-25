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

// Expiry is measured from the record's last change, not its creation. Saving
// the PID of a phone question or runner is not a change; see SaveKeepingAge.
const Expiry = 4 * time.Hour

// An answer from the terminal, the Herdr popup, or the phone moves a request
// from pending to approved or declined. RunApproved moves an approved request
// to running before its run, and to ran or interrupted after it ends.
const (
	StatePending  = "pending"
	StateApproved = "approved"
	StateDeclined = "declined"
	// Found under the lock, it means the run died, so it is never run again.
	StateRunning = "running"
	StateRan     = "ran"
	// A run ended without pdev knowing whether the tool changed, such as a
	// timeout or a bad reply. Like running, it is never run again.
	StateInterrupted = "interrupted"
)

// Answers from the popup, the terminal prompt, and the phone. ChoiceNone means
// no answer yet; ChoiceDismiss and ChoiceFocus close the popup without one.
const (
	ChoiceNone    = ""
	ChoiceYes     = "yes"
	ChoiceNo      = "no"
	ChoiceDismiss = "dismiss"
	ChoiceFocus   = "focus"
	// The request shown stopped waiting, as after a phone answer, so the popup
	// moves on without an answer.
	ChoiceGone = "gone"
)

// The fields every saved request holds. Record and Envelope embed it, so
// encoding/json writes its fields as top-level keys of every saved request.
type Shared struct {
	ID        string    `json:"id"`
	Directory string    `json:"directory,omitempty"`
	Created   time.Time `json:"created"`

	// The request's state and result.
	Updated   time.Time `json:"updated"`
	State     string    `json:"state"`
	Exit      int       `json:"exit_code"`
	Output    string    `json:"output,omitempty"`
	MoshiPID  int       `json:"moshi_pid,omitempty"`
	RunnerPID int       `json:"runner_pid,omitempty"`
	Dismissed bool      `json:"dismissed,omitempty"`
	// Why the last phone question ended without an answer, such as
	// "exit status 4: moshi-hook: can't ask on your phone: ...". Cleared when
	// a new question starts.
	MoshiError string `json:"moshi_error,omitempty"`

	// Who asked, shown to the approver.
	SessionID    string `json:"session_id,omitempty"`
	SessionTitle string `json:"session_title,omitempty"`
	Workspace    string `json:"workspace,omitempty"` // Herdr label, or the ID when unlabeled.
	PaneID       string `json:"pane_id,omitempty"`   // For g and the sidebar marker.
}

// A GitHub request, saved by Write as the payload of a GitHub envelope.
// Changing a JSON tag drops that field from requests an older build saved.
type Record struct {
	Shared

	// The gh command as the agent made it.
	Args         []string `json:"args"`
	Title        string   `json:"title"`
	Body         string   `json:"body"`
	BodyFile     bool     `json:"body_file"`
	ApprovalText string   `json:"approval_text"`
	// The real gh found when the request was created. The detached runner
	// starts from a popup or phone environment whose PATH may lack it.
	GH string `json:"gh,omitempty"`

	// Context shown to the approver.
	Repo    string `json:"repo,omitempty"`
	PRTitle string `json:"pr_title,omitempty"` // Looked up when the request sets no title.
}

// Returns the GitHub runner's input. The payload is the whole record, since it
// holds the approved gh arguments and text.
func (rec Record) BuildRunInput() (RunInput, error) {
	payload, err := json.Marshal(rec)
	if err != nil {
		return RunInput{}, err
	}
	in := RunInput{ID: rec.ID, Directory: rec.Directory, Payload: payload}
	if len(rec.Args) > 1 {
		in.Action = rec.Args[1]
	}
	return in, nil
}

// Reads a GitHub request from its envelope, and gives an error for another
// tool's request. The record's Shared fields come from the envelope, since
// RunApproved saves the result there.
func Load(id string) (Record, error) {
	var rec Record
	env, err := loadExistingEnvelope(id)
	if err != nil {
		return rec, err
	}
	if env.SavedTool != GitHubTool {
		return rec, fmt.Errorf("request %s is for %s, not %s", id, env.SavedTool, GitHubTool)
	}
	err = json.Unmarshal(env.Payload, &rec)
	rec.Shared = env.Shared
	return rec, err
}

// Save records a change and restarts the four-hour expiry.
func Save(rec Record) error {
	rec.Updated = time.Now()
	return Write(rec)
}

// SaveKeepingAge saves a change that is not an answer, such as the PID of a
// phone question or runner, without restarting the four-hour expiry.
// Otherwise each rerun that replaced a failed phone question or runner would
// restart expiry, and the request would never expire. The caller holds the
// request lock.
func SaveKeepingAge(s Saved) error {
	shared := s.SharedFields()
	stored, err := Load(shared.ID)
	if err != nil {
		return err
	}
	shared.Updated = stored.Updated
	return s.writeFile()
}

// Write saves rec with its Updated time as given; Save is for a change.
func Write(rec Record) error {
	env, err := buildGitHubEnvelope(rec)
	if err != nil {
		return err
	}
	return env.writeFile()
}

// Builds the envelope that Write saves, with the whole record as its payload.
// Its Action is the gh subcommand, since githubRunner.CheckReady refuses an
// envelope whose Action differs.
func buildGitHubEnvelope(rec Record) (*Envelope, error) {
	in, err := rec.BuildRunInput()
	if err != nil {
		return nil, err
	}
	return &Envelope{
		Shared: rec.Shared, Version: EnvelopeVersion, SavedTool: GitHubTool, Action: in.Action,
		Adapter: GitHubAdapter, Payload: in.Payload, PayloadSHA256: hashSHA256(in.Payload),
		SavedCard: BuildPRCard(rec),
	}, nil
}

// Replacing the completed temporary file keeps readers from seeing a partial record.
func writeJSON(path string, v any) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	file, err := os.CreateTemp(dir, ".record-")
	if err != nil {
		return err
	}
	defer os.Remove(file.Name())
	if _, err := file.Write(append(data, '\n')); err != nil {
		file.Close()
		return err
	}
	if err := file.Close(); err != nil {
		return err
	}
	return os.Rename(file.Name(), path)
}

// Waits for the lock of one request, of any tool, and holds it until the file
// is closed.
func Lock(id string) (*os.File, error) { return lockPath(buildEnvelopePath(id)) }

// Waits for the lock beside the request saved at path.
func lockPath(path string) (*os.File, error) {
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return nil, err
	}
	file, err := os.OpenFile(path+".lock", os.O_CREATE|os.O_RDWR, 0o600)
	if err != nil {
		return nil, err
	}
	if err := syscall.Flock(int(file.Fd()), syscall.LOCK_EX); err != nil {
		file.Close()
		return nil, err
	}
	return file, nil
}

func Expired(rec Record) bool {
	return time.Since(rec.Updated) > Expiry
}

// Returns the pending GitHub requests the popup visits, oldest first.
func Queued() []Record { return pendingRecords(false) }

// Inbox also includes dismissed requests, which the inbox still lists.
func Inbox() []Record { return pendingRecords(true) }

// Oldest first; Updated moves forward when a record changes, so it cannot
// order the queue.
func pendingRecords(includeDismissed bool) []Record {
	entries, err := os.ReadDir(buildEnvelopeDir())
	if err != nil {
		return nil
	}
	var records []Record
	for _, entry := range entries {
		if filepath.Ext(entry.Name()) != ".json" {
			continue
		}
		rec, err := Load(strings.TrimSuffix(entry.Name(), ".json"))
		if err == nil && rec.State == StatePending && !Expired(rec) && (includeDismissed || !rec.Dismissed) {
			records = append(records, rec)
		}
	}
	slices.SortFunc(records, func(a, b Record) int { return a.Created.Compare(b.Created) })
	return records
}
