package approval

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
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

// Where an answer came from, saved as Record.AnsweredVia.
const (
	AnsweredPopupKey = "popup key" // yes or no typed in the Herdr popup
	AnsweredPopupTap = "popup tap" // a second tap on a popup button
	AnsweredTerminal = "terminal"  // pde-pr-approve ID
	AnsweredPhone    = "phone"     // the Moshi question
)

// The record file format. LoadRecord refuses any other version, and the hub's
// RECORD_VERSION in hub/src/external/requests.rs must change with it.
const RecordVersion = 1

// One request of any tool, saved as $XDG_STATE_HOME/pde/approval/ID.json.
// Changing a JSON tag drops that field from requests an older build saved.
type Record struct {
	Version   int       `json:"version"`
	ID        string    `json:"id"`
	Tool      string    `json:"tool"`   // The registry name, such as "github".
	Action    string    `json:"action"` // The request's subcommand, such as "merge".
	Directory string    `json:"directory,omitempty"`
	Created   time.Time `json:"created"`
	// The registry's program for Tool when the request was made. BuildRunInput
	// refuses to run once the registry names another.
	Adapter string `json:"adapter"`

	// What the user approves. The adapter made both from the agent's request.
	Payload       json.RawMessage `json:"payload"`
	PayloadSHA256 string          `json:"payload_sha256"`
	Card          Card            `json:"card"`

	// The request's state and the result of its run.
	Updated   time.Time `json:"updated"`
	State     string    `json:"state"`
	Exit      int       `json:"exit_code"`
	Output    string    `json:"output,omitempty"`
	Key       string    `json:"key,omitempty"`
	URL       string    `json:"url,omitempty"`
	Verified  bool      `json:"verified,omitempty"`
	Unchanged bool      `json:"unchanged,omitempty"`
	MoshiPID  int       `json:"moshi_pid,omitempty"`
	RunnerPID int       `json:"runner_pid,omitempty"`
	Dismissed bool      `json:"dismissed,omitempty"`
	// Why the last phone question ended without an answer, such as
	// "exit status 4: moshi-hook: can't ask on your phone: ...". Cleared when
	// a new question starts.
	MoshiError string `json:"moshi_error,omitempty"`
	// Where the answer came from, one of the Answered values, so a decline
	// nobody remembers making can be traced.
	AnsweredVia string `json:"answered_via,omitempty"`

	// Who asked, shown to the approver.
	SessionID    string `json:"session_id,omitempty"`
	SessionTitle string `json:"session_title,omitempty"`
	Workspace    string `json:"workspace,omitempty"` // Herdr label, or the ID when unlabeled.
	PaneID       string `json:"pane_id,omitempty"`   // For g and the sidebar marker.
}

// A record saved by a newer pdev. The queue leaves it out, and the request is
// never answered or run.
type NewerVersion struct {
	ID      string
	Version int
}

func (e *NewerVersion) Error() string {
	return fmt.Sprintf("request %s has version %d and needs a newer pdev", e.ID, e.Version)
}

// Hashes tool, action, the request's bytes and requestDir as one JSON array,
// so no request content can move a field boundary. The ID needs no adapter
// call, so a rerun finds its saved request even after the tool changed.
func BuildRecordID(tool, action string, request []byte, requestDir string) string {
	fields, _ := json.Marshal([]any{tool, action, request, requestDir})
	return hashSHA256(fields)
}

// How long an ID from BuildRecordID is, the hex form of a SHA-256 hash.
const recordIDLength = 2 * sha256.Size

// Refuses an ID that BuildRecordID could not have made. Callers check before
// they read a file, since an ID such as "../x" would name one outside the
// state folder.
func CheckRecordID(id string) error {
	hasIDLength := len(id) == recordIDLength
	hasOnlyHexDigits := strings.Trim(id, "0123456789abcdef") == ""
	if hasIDLength && hasOnlyHexDigits {
		return nil
	}
	return fmt.Errorf("%q is not a request ID, which is %d characters of 0-9 and a-f; the program that filed the request printed the ID", id, recordIDLength)
}

// Returns the unexpired record of this request, or has the adapter prepare a
// new pending one and saves it, under the request lock. With retry set, a
// record whose run failed with Unchanged is prepared again.
func LoadOrCreateRecord(a Adapter, action, requestDir string, request []byte, retry bool) (*Record, error) {
	id := BuildRecordID(a.Tool(), action, request, requestDir)
	lock, err := Lock(id)
	if err != nil {
		return nil, err
	}
	defer lock.Close()
	rec, err := LoadRecord(id)
	switch {
	case errors.Is(err, os.ErrNotExist):
		// No request is saved yet, so one is prepared below.
	case err != nil:
		return nil, err
	case !rec.needsPreparingAgain(retry):
		return rec, nil
	}
	entry, err := findEntry(a.Tool())
	if err != nil {
		return nil, err
	}
	prepared, err := prepareCheckedCard(a, action, request, requestDir)
	if err != nil {
		return nil, err
	}
	// Saved as json.Marshal writes it, compact and escaped, so the hash
	// matches the payload LoadRecord reads back.
	payload, err := json.Marshal(prepared.Payload)
	if err != nil {
		return nil, err
	}
	rec = &Record{
		Version:       RecordVersion,
		ID:            id,
		Tool:          a.Tool(),
		Action:        action,
		Directory:     requestDir,
		Created:       time.Now(),
		Adapter:       entry.Program,
		Payload:       payload,
		PayloadSHA256: hashSHA256(payload),
		Card:          prepared.Card,
		State:         StatePending,
		SessionID:     os.Getenv("OPENCODE_SESSION_ID"),
	}
	return rec, rec.SaveChange()
}

// Reports whether rec expired, or retry asks again after a run that failed
// with Unchanged. An expired record of any state is replaced, so after four
// hours the same request needs a new approval and may run again.
func (rec *Record) needsPreparingAgain(retry bool) bool {
	ran := rec.State == StateRan
	exitedNonzero := rec.Exit != 0
	failedUnchanged := ran && exitedNonzero && rec.Unchanged
	expired := Expired(rec)
	return expired || (retry && failedUnchanged)
}

// Returns the adapter's error, or CheckCard's error when the adapter succeeds.
func prepareCheckedCard(a Adapter, action string, request []byte, requestDir string) (Prepared, error) {
	prepared, err := a.PrepareRequest(context.Background(), action, request, requestDir)
	if err == nil {
		err = CheckCard(prepared.Card)
	}
	return prepared, err
}

// Loads one request of any tool by its ID. A missing request gives an error
// that wraps os.ErrNotExist, and a record a newer pdev saved gives a
// *NewerVersion error.
func LoadRecord(id string) (*Record, error) {
	if err := CheckRecordID(id); err != nil {
		return nil, err
	}
	data, err := os.ReadFile(buildRecordPath(id))
	if err != nil {
		return nil, fmt.Errorf("request %s: %w", id, err)
	}
	rec := &Record{}
	// A newer version may change a field's type, so its version is read
	// even when decoding fails.
	decodeErr := json.Unmarshal(data, rec)
	switch {
	case rec.Version > RecordVersion:
		return nil, &NewerVersion{ID: id, Version: rec.Version}
	case decodeErr != nil:
		return nil, decodeErr
	case rec.Version != RecordVersion:
		return nil, fmt.Errorf("request %s has no known version", id)
	}
	return rec, nil
}

// Saves a change and restarts the four-hour expiry.
func (rec *Record) SaveChange() error {
	rec.Updated = time.Now()
	return Write(rec)
}

// SaveKeepingAge saves a change that is not an answer, such as the PID of a
// phone question or runner, without restarting the four-hour expiry.
// Otherwise each rerun that replaced a failed phone question or runner would
// restart expiry, and the request would never expire. The caller holds the
// request lock.
func SaveKeepingAge(rec *Record) error {
	stored, err := LoadRecord(rec.ID)
	if err != nil {
		return err
	}
	rec.Updated = stored.Updated
	return Write(rec)
}

// Saves rec with its Updated time as given; SaveChange is for a change.
func Write(rec *Record) error {
	if err := CheckRecordID(rec.ID); err != nil {
		return err
	}
	return writeJSON(buildRecordPath(rec.ID), rec)
}

// Refuses a payload that no longer matches its hash, such as one changed by
// a careless hand edit, and a request whose adapter is no longer the one the
// registry names. Either error leaves the request approved and runs nothing.
func (rec *Record) BuildRunInput() (RunInput, error) {
	if hashSHA256(rec.Payload) != rec.PayloadSHA256 {
		return RunInput{}, fmt.Errorf("request %s: its payload does not match payload_sha256", rec.ID)
	}
	if !isStillRegistered(rec.Tool, rec.Adapter) {
		return RunInput{}, fmt.Errorf("request %s: %s is not the adapter of %s", rec.ID, rec.Adapter, rec.Tool)
	}
	return RunInput{ID: rec.ID, Action: rec.Action, Directory: rec.Directory, Payload: rec.Payload}, nil
}

// Copies the result of the run into rec, for the next save.
func (rec *Record) setResult(res RunResult) {
	rec.Exit, rec.Output = res.Exit, res.Output
	rec.Key, rec.URL, rec.Verified, rec.Unchanged = res.Key, res.URL, res.Verified, res.Unchanged
}

// Returns the one folder that holds every tool's requests.
func stateDir() string {
	root := os.Getenv("XDG_STATE_HOME")
	if root == "" {
		home, _ := os.UserHomeDir()
		root = filepath.Join(home, ".local", "state")
	}
	return filepath.Join(root, "pde", "approval")
}

func buildRecordPath(id string) string {
	return filepath.Join(stateDir(), id+".json")
}

func hashSHA256(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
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

// Lock waits for the request's lock and holds it until the file is closed.
func Lock(id string) (*os.File, error) {
	if err := CheckRecordID(id); err != nil {
		return nil, err
	}
	path := buildRecordPath(id)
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

func Expired(rec *Record) bool {
	return time.Since(rec.Updated) > Expiry
}

// Queued returns the pending requests the popup visits, oldest first.
func Queued() []*Record { return pendingRecords(false) }

// Inbox also includes dismissed requests, which the inbox still lists.
func Inbox() []*Record { return pendingRecords(true) }

// Oldest first; Updated moves forward when a record changes, so it cannot
// order the queue. A file LoadRecord refuses, such as one a newer pdev saved,
// is left out, so no screen answers it.
func pendingRecords(includeDismissed bool) []*Record {
	entries, err := os.ReadDir(stateDir())
	if err != nil {
		return nil
	}
	var records []*Record
	for _, entry := range entries {
		id, isRequest := strings.CutSuffix(entry.Name(), ".json")
		if !isRequest {
			continue
		}
		rec, err := LoadRecord(id)
		if err != nil {
			continue
		}
		isPending := rec.State == StatePending
		isListed := includeDismissed || !rec.Dismissed
		isUnexpired := !Expired(rec)
		if isPending && isListed && isUnexpired {
			records = append(records, rec)
		}
	}
	slices.SortFunc(records, func(a, b *Record) int { return a.Created.Compare(b.Created) })
	return records
}
