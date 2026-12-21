package approval

import (
	"errors"
	"os"
	"slices"
	"testing"
	"time"
)

// Saves s as a request created age ago.
func saveAged(t *testing.T, s Saved, age time.Duration) {
	t.Helper()
	s.Common().Created = time.Now().Add(-age)
	if err := s.Save(); err != nil {
		t.Fatal(err)
	}
}

// A pending envelope of the demo tool.
func buildDemoEnvelope(id string) *Envelope {
	return &Envelope{Shared: Shared{ID: id, State: StatePending}, Version: EnvelopeVersion, SavedTool: "demo"}
}

// The IDs of Queue(includeDismissed), in its order.
func listQueueIDs(includeDismissed bool) []string {
	var ids []string
	for _, s := range Queue(includeDismissed) {
		ids = append(ids, s.Common().ID)
	}
	return ids
}

// Queue orders requests by creation time, so the oldest request comes first
// whichever tool saved it.
func TestQueueListsEveryToolOldestFirst(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	saveAged(t, &Record{Shared: Shared{ID: "pr-new", State: StatePending}}, 0)
	saveAged(t, &Record{Shared: Shared{ID: "pr-old", State: StatePending}}, 2*time.Minute)
	saveAged(t, buildDemoEnvelope("env-mid"), time.Minute)

	got := listQueueIDs(false)

	if want := []string{"pr-old", "env-mid", "pr-new"}; !slices.Equal(got, want) {
		t.Errorf("queue = %v, want %v", got, want)
	}
}

// A request that ran, expired or was dismissed must not be asked about again.
// includeDismissed brings back only the dismissed one.
func TestQueueFiltersStateAgeAndDismissed(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	saveAged(t, buildDemoEnvelope("pending"), 2*time.Minute)
	ran := buildDemoEnvelope("ran")
	ran.State = StateRan
	saveAged(t, ran, 0)
	saveAged(t, &Record{Shared: Shared{ID: "dismissed", State: StatePending, Dismissed: true}}, time.Minute)
	stale := time.Now().Add(-Expiry - time.Minute)
	if err := Write(Record{Shared: Shared{ID: "expired", State: StatePending, Updated: stale}}); err != nil {
		t.Fatal(err)
	}

	hidden, all := listQueueIDs(false), listQueueIDs(true)

	if want := []string{"pending"}; !slices.Equal(hidden, want) {
		t.Errorf("Queue(false) = %v, want %v", hidden, want)
	}
	if want := []string{"pending", "dismissed"}; !slices.Equal(all, want) {
		t.Errorf("Queue(true) = %v, want %v", all, want)
	}
}

// pde-gh-write saves each GitHub request with Save. The request must show in
// the queue and, once answered, run once, and Load must read its result.
func TestSavedRecordQueuesAndRunsOnce(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	if err := Save(Record{Shared: Shared{ID: "req1", State: StatePending}, Args: []string{"pr", "create"}}); err != nil {
		t.Fatal(err)
	}
	queue := Queue(false)
	answered, err := Load("req1")
	if err != nil {
		t.Fatal(err)
	}
	answered.State = StateApproved
	if err := Save(answered); err != nil {
		t.Fatal(err)
	}
	runner := &countingRunner{}

	first, _, firstErr := RunApproved("req1", runner)
	second, _, secondErr := RunApproved("req1", runner)

	if len(queue) != 1 || queue[0].Tool() != GitHubTool {
		t.Errorf("queue has %d requests, want the one GitHub request", len(queue))
	}
	if first != OutcomeRan || second != OutcomeRanEarlier || runner.calls != 1 {
		t.Errorf("outcomes %v (%v) then %v (%v) after %d runs, want ran then ran earlier after one run", first, firstErr, second, secondErr, runner.calls)
	}
	saved, err := Load("req1")
	if err != nil || saved.State != StateRan || saved.Output != "done\n" {
		t.Errorf("Load read state %q with output %q (%v), want ran with done", saved.State, saved.Output, err)
	}
}

// Load returns a GitHub Record. Another tool's request read as one would have
// no gh arguments, and saving it back would replace that request.
func TestLoadRefusesOtherToolsRequest(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	saveAged(t, buildDemoEnvelope("env1"), 0)

	_, err := Load("env1")

	if err == nil {
		t.Error("Load read a demo envelope as a GitHub record, want an error")
	}
}

// A nil request with no error would crash RunApproved, which calls Tool on the
// request it loads.
func TestLoadAnyReportsMissingRequest(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())

	s, err := LoadAny("missing")

	if s != nil || !errors.Is(err, os.ErrNotExist) {
		t.Errorf("LoadAny = %T, %v, want nil and os.ErrNotExist", s, err)
	}
}
