package cmd

import (
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// A pending envelope of the demo tool, as another tool's request saves it.
func buildDemoEnvelope(id string) *approval.Envelope {
	return &approval.Envelope{
		Shared:    approval.Shared{ID: id, State: approval.StatePending},
		Version:   approval.EnvelopeVersion,
		SavedTool: "demo",
		SavedCard: approval.Card{Tool: "Demo tracker", Action: "comment", Target: "#12"},
	}
}

// An approval must start the program that runs that kind of request, with the
// runner flag and the request's ID. Starting pde-gh for another tool's request
// fails its tool check, so the approved request would never run.
func TestRecordAnswerStartsRunnerByKind(t *testing.T) {
	terminal := func(id string) { saveAnswer(id, approval.ChoiceYes) }
	phone := func(id string) { moshiAsk([]string{id}) }
	for _, tc := range []struct {
		name    string
		request approval.Saved
		answer  func(id string)
		want    string
	}{
		{
			name:    "terminal GitHub request",
			request: &approval.Record{Shared: approval.Shared{ID: "app", State: approval.StatePending}},
			answer:  terminal,
			want:    "pde-gh --pde-runner app",
		},
		{
			name:    "terminal, other tool's request",
			request: buildDemoEnvelope("demo-terminal"),
			answer:  terminal,
			want:    "request --pde-runner demo-terminal",
		},
		{
			name:    "phone, other tool's request",
			request: buildDemoEnvelope("demo-phone"),
			answer:  phone,
			want:    "request --pde-runner demo-phone",
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			// The fake moshi-hook approves at once for the phone case.
			approvaltest.FakeMoshiHook(t, "exit 0")
			started := writeFakeRunners(t)
			approvaltest.Replace(t, &runnerStart, startRunner)
			id := tc.request.SharedFields().ID
			if err := tc.request.SaveChange(); err != nil {
				t.Fatal(err)
			}

			tc.answer(id)

			got, err := approval.LoadSavedRequest(id)
			if err != nil {
				t.Fatal(err)
			}
			if state := got.SharedFields().State; state != approval.StateApproved {
				t.Fatalf("request %s is %s after the answer, want approved", id, state)
			}
			waitForFile(t, started)
			if line, _ := os.ReadFile(started); string(line) != tc.want+"\n" {
				t.Errorf("runner started as %q, want %q", line, tc.want)
			}
		})
	}
}

// An approved request must run through the real request binary. A
// runner that cannot read its flag would leave other tools' requests waiting.
func TestAnswerStartsRequestRunner(t *testing.T) {
	bin := buildRequestProgram(t)
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	log := approvaltest.FakeAdapter(t, "demo", `case $1 in
prepare) echo '{"protocol": 1, "payload": {}, "card": {"full": "add a comment", "risk": "normal", "phone": "ask"}}' ;;
run) echo '{"protocol": 1, "exit": 0, "output": "added app-31"}' ;;
esac`)
	approvaltest.Replace(t, &findSibling, func(name string) (string, error) { return filepath.Join(bin, name), nil })
	approvaltest.Replace(t, &runnerStart, startRunner)
	id := saveDemoRequest(t)

	saveAnswer(id, approval.ChoiceYes)

	// The runner is detached, so its result shows up only in the saved request.
	deadline := time.Now().Add(10 * time.Second)
	for !hasRequestRun(id) {
		if time.Now().After(deadline) {
			env, _, err := approval.LoadEnvelope(id)
			t.Fatalf("request %s = %#v, %v after 10 seconds, want ran", id, env, err)
		}
		time.Sleep(50 * time.Millisecond)
	}
	if data, _ := os.ReadFile(log); string(data) != "prepare\nrun\n" {
		t.Errorf("adapter log = %q, want one prepare and one run", data)
	}
}

// Builds the real request program and returns its folder. Call it before
// FakeAdapter changes XDG_CONFIG_HOME, where go reads its settings.
func buildRequestProgram(t *testing.T) string {
	t.Helper()
	bin := t.TempDir()
	build := exec.Command("go", "build", "-o", bin, ".")
	// TestMain runs the tests outside the checkout, so build from this file's folder.
	_, thisFile, _, _ := runtime.Caller(0)
	build.Dir = filepath.Join(filepath.Dir(thisFile), "..", "..", "cmd", "request")
	if out, err := build.CombinedOutput(); err != nil {
		t.Fatalf("go build = %v\n%s", err, out)
	}
	return bin
}

// Reports whether the detached runner has saved request id as ran.
func hasRequestRun(id string) bool {
	env, _, err := approval.LoadEnvelope(id)
	if err != nil {
		return false
	}
	return env.State == approval.StateRan
}

// Saves a pending demo request, as the request program does, and returns
// its ID.
func saveDemoRequest(t *testing.T) string {
	t.Helper()
	adapter, err := approval.FindAdapter("demo")
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	request := []byte(`{"comment": "first text"}`)
	id := approval.BuildEnvelopeID("demo", "comment", request, dir)
	if _, err := approval.LoadOrCreateEnvelope(adapter, "comment", dir, id, request, false); err != nil {
		t.Fatal(err)
	}
	return id
}

// Puts fake pde-gh and request programs where findSibling looks, and
// returns the file the started one writes its name and arguments to.
func writeFakeRunners(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	started := filepath.Join(dir, "started")
	// Moved into place whole, so waitForFile never sees half a line.
	body := `echo "${0##*/} $*" > "` + started + `.tmp" && mv "` + started + `.tmp" "` + started + `"`
	for _, name := range []string{"pde-gh", "request"} {
		approvaltest.WriteScript(t, dir, name, body)
	}
	approvaltest.Replace(t, &findSibling, func(name string) (string, error) { return filepath.Join(dir, name), nil })
	return started
}
