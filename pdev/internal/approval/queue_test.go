package approval

import (
	"slices"
	"testing"
	"time"
)

// Saves a request whose creation time is the given age in the past.
func saveAged(t *testing.T, s Saved, age time.Duration) {
	t.Helper()
	s.SharedFields().Created = time.Now().Add(-age)
	if err := s.SaveChange(); err != nil {
		t.Fatal(err)
	}
}

// A pending envelope of a made-up tool named demo.
func buildDemoEnvelope(id string) *Envelope {
	return &Envelope{Shared: Shared{ID: id, State: StatePending}, Version: EnvelopeVersion, SavedTool: "demo"}
}

// The IDs of ListQueue(includeDismissed), in its order.
func listQueueIDs(includeDismissed bool) []string {
	var ids []string
	for _, s := range ListQueue(includeDismissed) {
		ids = append(ids, s.SharedFields().ID)
	}
	return ids
}

// The user answers the request that has waited longest first. Sorting each
// tool's requests apart would put a new GitHub request ahead of an older one
// from another tool.
func TestListQueueOrdersToolsOldestFirst(t *testing.T) {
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
func TestListQueueFiltersStateAgeDismissed(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// Created long ago but saved just now, since expiry counts from the last change.
	saveAged(t, buildDemoEnvelope("pending"), Expiry+time.Minute)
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
		t.Errorf("ListQueue(false) = %v, want %v", hidden, want)
	}
	if want := []string{"pending", "dismissed"}; !slices.Equal(all, want) {
		t.Errorf("ListQueue(true) = %v, want %v", all, want)
	}
}
