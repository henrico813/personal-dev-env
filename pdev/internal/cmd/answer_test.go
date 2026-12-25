package cmd

import (
	"os"
	"path/filepath"
	"testing"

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
