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

// Queue merges both folders by creation time, so the oldest request comes
// first whichever tool saved it.
func TestQueueMergesFoldersOldestFirst(t *testing.T) {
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

// A nil request with no error would crash RunApproved, which calls Tool on the
// request it loads.
func TestLoadAnyReportsMissingRequest(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())

	s, err := LoadAny("missing")

	if s != nil || !errors.Is(err, os.ErrNotExist) {
		t.Errorf("LoadAny = %T, %v, want nil and os.ErrNotExist", s, err)
	}
}
