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
	"time"
)

// The envelope file format. LoadEnvelope refuses any other version.
const EnvelopeVersion = 1

// The Adapter of every GitHub envelope, since GitHub has no registry file.
const GitHubAdapter = "builtin:github"

// A request of any tool, saved in $XDG_STATE_HOME/pde/approval/ID.json.
// Changing a JSON tag drops that field from requests an older build saved.
type Envelope struct {
	Shared
	Version   int    `json:"version"`
	SavedTool string `json:"tool"` // Not Tool, which is Saved's method name.
	Action    string `json:"action"`
	// The registry program at creation, or GitHubAdapter. BuildRunInput
	// refuses to run once the registry names another.
	Adapter       string          `json:"adapter"`
	Payload       json.RawMessage `json:"payload"`
	PayloadSHA256 string          `json:"payload_sha256"`
	SavedCard     Card            `json:"card"` // Not Card, which is Saved's method name.
	Key           string          `json:"key,omitempty"`
	URL           string          `json:"url,omitempty"`
	Verified      bool            `json:"verified,omitempty"`
	Unchanged     bool            `json:"unchanged,omitempty"`
}

// An envelope saved by a newer pdev. ListQueue leaves it out, and the request is
// never answered or run.
type NewerVersion struct {
	ID, State string
	Created   time.Time
	Version   int
}

func (e *NewerVersion) Error() string {
	return fmt.Sprintf("request %s has version %d and needs a newer pdev", e.ID, e.Version)
}

// Hashes tool, action, the request file's bytes and requestDir as one JSON
// array, so no file content can move a field boundary. The ID needs no adapter
// call, so a rerun finds its saved request even after the tool changed.
func BuildEnvelopeID(tool, action string, request []byte, requestDir string) string {
	fields, _ := json.Marshal([]any{tool, action, request, requestDir})
	return hashSHA256(fields)
}

// Returns the unexpired envelope saved under id, or prepares and saves a new
// pending one, under the request lock. With retry set, an envelope whose run
// failed with Unchanged is prepared again.
func LoadOrCreateEnvelope(a Adapter, action, requestDir, id string, request []byte, retry bool) (*Envelope, error) {
	lock, err := Lock(id)
	if err != nil {
		return nil, err
	}
	defer lock.Close()
	env, found, err := LoadEnvelope(id)
	if err != nil {
		return nil, err
	}
	if found && !env.needsPreparingAgain(retry) {
		return env, nil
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
	// matches the payload LoadEnvelope reads back.
	payload, err := json.Marshal(prepared.Payload)
	if err != nil {
		return nil, err
	}
	env = &Envelope{
		Shared: Shared{ID: id, State: StatePending, Created: time.Now(),
			Directory: requestDir, SessionID: os.Getenv("OPENCODE_SESSION_ID")},
		Version: EnvelopeVersion, SavedTool: a.Tool(), Action: action, Adapter: entry.Program,
		Payload: payload, PayloadSHA256: hashSHA256(payload), SavedCard: prepared.Card,
	}
	return env, SaveEnvelope(env)
}

// Reports whether env expired, or retry asks again after a run that failed
// with Unchanged.
func (env *Envelope) needsPreparingAgain(retry bool) bool {
	expired := time.Since(env.Updated) > Expiry
	ran := env.State == StateRan
	exitedNonzero := env.Exit != 0
	failedUnchanged := ran && exitedNonzero && env.Unchanged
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

// Reports found=false when no file exists. Returns a *NewerVersion error for an
// envelope that a newer pdev saved.
func LoadEnvelope(id string) (env *Envelope, found bool, err error) {
	data, err := os.ReadFile(buildEnvelopePath(id))
	if errors.Is(err, os.ErrNotExist) {
		return nil, false, nil
	}
	if err != nil {
		return nil, true, err
	}
	env = &Envelope{}
	// A newer version may change a field's type, so its version is read
	// even when decoding fails.
	decodeErr := json.Unmarshal(data, env)
	switch {
	case env.Version > EnvelopeVersion:
		return nil, true, &NewerVersion{ID: env.ID, State: env.State, Created: env.Created, Version: env.Version}
	case decodeErr != nil:
		return nil, true, decodeErr
	case env.Version != EnvelopeVersion:
		return nil, true, fmt.Errorf("request %s has no known version", id)
	}
	return env, true, nil
}

// Saves a change and restarts the four-hour expiry, as Save does for a Record.
func SaveEnvelope(env *Envelope) error {
	env.Updated = time.Now()
	return env.writeFile()
}

func (env *Envelope) SharedFields() *Shared { return &env.Shared }

func (env *Envelope) BuildCard() Card { return env.SavedCard }

func (env *Envelope) Tool() string { return env.SavedTool }

// A GitHub envelope runs through pde-gh, like a Record, and any other tool's
// request through the request program.
func (env *Envelope) RunnerName() string {
	if env.SavedTool == GitHubTool {
		return "pde-gh"
	}
	return "request"
}

// Refuses a payload that no longer matches its hash, such as one changed by
// a careless hand edit, and a request whose program is no longer registered.
func (env *Envelope) BuildRunInput() (RunInput, error) {
	if hashSHA256(env.Payload) != env.PayloadSHA256 {
		return RunInput{}, fmt.Errorf("request %s: its payload does not match payload_sha256", env.ID)
	}
	if !IsStillRegistered(env.SavedTool, env.Adapter) {
		return RunInput{}, fmt.Errorf("request %s: %s is not the adapter of %s", env.ID, env.Adapter, env.SavedTool)
	}
	return RunInput{ID: env.ID, Action: env.Action, Directory: env.Directory, Payload: env.Payload}, nil
}

// Reports whether the one registry file for tool still names program. For
// GitHub, which has no registry file, it reports whether program is GitHubAdapter.
func IsStillRegistered(tool, program string) bool {
	if tool == GitHubTool {
		return program == GitHubAdapter
	}
	entry, err := findEntry(tool)
	return err == nil && entry.Program == program
}

func (env *Envelope) SetResult(res RunResult) {
	env.Exit, env.Output = res.Exit, res.Output
	env.Key, env.URL, env.Verified, env.Unchanged = res.Key, res.URL, res.Verified, res.Unchanged
}

func (env *Envelope) SaveChange() error { return SaveEnvelope(env) }

func (env *Envelope) writeFile() error { return writeJSON(buildEnvelopePath(env.ID), env) }

func buildEnvelopePath(id string) string {
	return filepath.Join(buildEnvelopeDir(), id+".json")
}

// Returns $XDG_STATE_HOME/pde/approval, the one folder of every tool's requests.
func buildEnvelopeDir() string {
	root := os.Getenv("XDG_STATE_HOME")
	if root == "" {
		home, _ := os.UserHomeDir()
		root = filepath.Join(home, ".local", "state")
	}
	return filepath.Join(root, "pde", "approval")
}

func hashSHA256(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}
