package cmd

import (
	"fmt"
	"os"
	"testing"
	"time"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
	"pdev/internal/terminal"
)

// On a phone, an impatient second tap lands on the next request, which has
// just appeared under the finger, and would approve it unread. Each queued
// request therefore opens with a settle pause and no selected button.
// TestPopupAppliesTapAndSettleRules checks that taps during the pause are
// ignored; this test checks that the queue applies the pause and the reset
// to every request, not only the first.
func TestQueuedPopupsSettleAndStartUnselected(t *testing.T) {
	master, layout := queueTwoMerges(t)
	press := fmt.Sprintf("\x1b[<0;10;%dM", layout.ApproveTop)
	// Run the queue in the background; approvePopup returns once no
	// undismissed request is left.
	done := make(chan int, 1)
	go func() { done <- approvePopup("first") }()

	// The first popup settles too; wait for the redraw that clears its notice.
	approvaltest.ReadUntil(t, master, "Typed:")
	approvaltest.ShownBeforeAnswer(t, master, "Typed:", done)
	// Approve the first request with a selecting tap and a confirming tap.
	approvaltest.WriteTerminal(t, master, press)
	approvaltest.ShownBeforeAnswer(t, master, "tap APPROVE again to confirm", done)
	approvaltest.WriteTerminal(t, master, press)
	// The second request opens with the pause notice. Wait for the redraw that
	// clears it, so the taps below land after the pause.
	approvaltest.ReadUntil(t, master, terminal.SettleNotice)
	approvaltest.ShownBeforeAnswer(t, master, "Typed:", done)
	if second, err := approval.Load("second"); err != nil || second.State != approval.StatePending {
		t.Fatalf("second request = %#v, %v; want pending", second, err)
	}
	// The first request's confirmed selection must not carry over, so one tap
	// only selects.
	approvaltest.WriteTerminal(t, master, press)
	approvaltest.ShownBeforeAnswer(t, master, "tap APPROVE again to confirm", done)
	approvaltest.WriteTerminal(t, master, press)

	select {
	case <-done:
	case <-time.After(5 * time.Second):
		t.Fatal("a tap after the settle time was ignored")
	}
	if second, err := approval.Load("second"); err != nil || second.State != approval.StateApproved {
		t.Fatalf("second request = %#v, %v; want approved", second, err)
	}
}

// queueTwoMerges saves two pending merges, oldest first, and points the popup
// at a new pseudo-terminal. It returns the terminal's master side and the
// first request's button layout.
func queueTwoMerges(t *testing.T) (*os.File, terminal.Layout) {
	t.Helper()
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	now := time.Now()
	for i, id := range []string{"first", "second"} {
		rec := approval.Record{
			Shared: approval.Shared{
				ID:           id,
				State:        approval.StatePending,
				Created:      now.Add(time.Duration(i) * time.Second),
				Workspace:    "app",
				SessionTitle: "fix login",
			},
			Args: []string{"pr", "merge", fmt.Sprint(i + 1)},
		}
		if err := approval.Save(rec); err != nil {
			t.Fatal(err)
		}
	}
	master, tty := approvaltest.OpenPTY(t)
	approvaltest.SetPopupSize(t, tty, 37, 14)
	approvaltest.Replace(t, &popupIn, approvaltest.PopupTerminal(t, tty))
	approvaltest.Replace(t, &popupOut, tty)
	_, layout := terminal.PopupScreen(
		terminal.View{Card: approval.Card{Action: "merge", Target: "#1"}, Queue: "1 of 2"},
		37,
		14,
	)
	return master, layout
}

// Herdr shows one popup at a time, and a popup left open in a workspace the
// user is not viewing hid every later request: Herdr refused their popups
// and could not say where the open one was. The popup must save its
// workspace while it is open, and only then, or the inbox cannot lead the
// user to it.
func TestPopupShowsAskerAndSavesWorkspace(t *testing.T) {
	master, _ := queueTwoMerges(t)
	// Herdr passes the workspace only in the plugin context, as in this
	// trimmed copy from a real popup.
	t.Setenv("HERDR_PLUGIN_CONTEXT_JSON", `{"workspace_id":"w1G","workspace_label":"home-docs-stash","tab_id":"w1G:t1","focused_pane_id":"w1G:p1","invocation_source":"api","correlation_id":"plugin-pane"}`)
	done := make(chan int, 1)
	go func() { done <- approvePopup("first") }()

	// The popup saves its workspace before it draws, and it shows who asked.
	approvaltest.ReadUntil(t, master, "app / fix login")
	approvaltest.ReadUntil(t, master, "Typed:")
	open, openErr := approval.LoadPopup()
	// g closes the popup at once.
	approvaltest.WriteTerminal(t, master, "g")
	approvaltest.Receive(t, done)
	_, closedErr := approval.LoadPopup()

	if openErr != nil || open.PID != os.Getpid() || open.Workspace != "w1G" {
		t.Fatalf("while open: popup = %#v, %v", open, openErr)
	}
	if closedErr == nil {
		t.Fatal("popup location kept after the popup closed")
	}
}

// Dismissing must stop a request from reopening in the popup queue while
// the inbox can still find it. Dismissing first used the save that records an
// answer, which restarted the four-hour expiry, so a request dismissed and
// reopened from the inbox could keep waiting indefinitely.
func TestDismissRequestHidesAndKeepsAge(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The GitHub request was last changed an hour ago, and the demo tool's just now.
	saved := time.Now().Add(-time.Hour).Round(0)
	rec := approval.Record{
		Shared: approval.Shared{ID: "dismissed", State: approval.StatePending, Updated: saved},
	}
	if err := approval.Write(rec); err != nil {
		t.Fatal(err)
	}
	if err := approval.SaveEnvelope(buildDemoEnvelope("demo-dismissed")); err != nil {
		t.Fatal(err)
	}
	env, err := approval.LoadSavedRequest("demo-dismissed")
	if err != nil {
		t.Fatal(err)
	}

	dismissRequest(rec.ID)
	dismissRequest("demo-dismissed")

	if got := approval.ListQueue(false); len(got) != 0 {
		t.Fatalf("visible pending = %d", len(got))
	}
	ages := map[string]time.Time{}
	for _, s := range approval.ListQueue(true) {
		ages[s.SharedFields().ID] = s.SharedFields().Updated
	}
	want := map[string]time.Time{rec.ID: saved, "demo-dismissed": env.SharedFields().Updated}
	if len(ages) != len(want) {
		t.Fatalf("inbox pending = %v, want %v", ages, want)
	}
	for id, updated := range want {
		if !ages[id].Equal(updated) {
			t.Errorf("dismissing %s moved the last change from %v to %v", id, updated, ages[id])
		}
	}
}

// An answer on the phone left the popup on a request that no longer waited.
// The popup must move to the next waiting request, and its first key must
// reach that request.
func TestPopupMovesOnKeepingNextKey(t *testing.T) {
	master, _ := queueTwoMerges(t)
	done := make(chan int, 1)
	go func() { done <- approvePopup("first") }()
	approvaltest.ReadUntil(t, master, "1 of 2")

	// A phone answer comes after many checks, so let the first check pass.
	time.Sleep(1500 * time.Millisecond)
	answerElsewhere(t, "first", approval.StateApproved)
	approvaltest.ShownBeforeAnswer(t, master, "1 of 1", done)
	// Let the first popup's reader pass its 100 ms wait, so a read it left
	// behind would take the key below.
	time.Sleep(300 * time.Millisecond)
	// q dismisses the second request, which leaves nothing in the queue.
	approvaltest.WriteTerminal(t, master, "q")
	code := approvaltest.Receive(t, done)

	second, err := approval.Load("second")
	if code != 0 || err != nil || !second.Dismissed {
		t.Fatalf("exit %d, second = %#v, %v; want exit 0 and second dismissed", code, second, err)
	}
}

// With no other request waiting, the popup must close once its request
// expires. Moving on must not dismiss or answer that request.
func TestPopupClosesUnsavedWhenRequestExpires(t *testing.T) {
	master, _ := queueTwoMerges(t)
	answerElsewhere(t, "second", approval.StateDeclined)
	done := make(chan int, 1)
	go func() { done <- approvePopup("first") }()
	approvaltest.ReadUntil(t, master, "Typed:")

	// The first request was last changed five hours ago, past its expiry.
	first, err := approval.Load("first")
	if err != nil {
		t.Fatal(err)
	}
	first.Updated = time.Now().Add(-5 * time.Hour)
	if err := approval.Write(first); err != nil {
		t.Fatal(err)
	}
	var code int
	select {
	case code = <-done:
	case <-time.After(5 * time.Second):
		t.Fatal("the popup stayed open on an expired request")
	}

	first, err = approval.Load("first")
	if code != 0 || err != nil || first.State != approval.StatePending || first.Dismissed {
		t.Fatalf("exit %d, first = %#v, %v; want exit 0 and first pending, not dismissed", code, first, err)
	}
}

// The popup must load another tool's request and keep it open past a
// still-waiting check, or that request cannot be answered in Herdr.
func TestApprovePopupAnswersOtherToolsRequest(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	env := buildDemoEnvelope("demo-popup")
	if err := approval.SaveEnvelope(env); err != nil {
		t.Fatal(err)
	}
	master, tty := approvaltest.OpenPTY(t)
	approvaltest.SetPopupSize(t, tty, 37, 14)
	approvaltest.Replace(t, &popupIn, approvaltest.PopupTerminal(t, tty))
	approvaltest.Replace(t, &popupOut, tty)
	_, layout := terminal.PopupScreen(terminal.View{Card: env.SavedCard, Queue: "1 of 1"}, 37, 14)
	press := fmt.Sprintf("\x1b[<0;10;%dM", layout.ApproveTop)
	done := make(chan int, 1)
	go func() { done <- approvePopup("demo-popup") }()

	approvaltest.ReadUntil(t, master, "Typed:")
	// Past one still-waiting check, which must find the request.
	time.Sleep(1500 * time.Millisecond)
	approvaltest.WriteTerminal(t, master, press)
	approvaltest.ShownBeforeAnswer(t, master, "tap APPROVE again to confirm", done)
	approvaltest.WriteTerminal(t, master, press)
	code := approvaltest.Receive(t, done)

	if code != 0 {
		t.Fatalf("exit %d, want 0", code)
	}
	got, err := approval.LoadSavedRequest("demo-popup")
	if err != nil {
		t.Fatal(err)
	}
	if state := got.SharedFields().State; state != approval.StateApproved {
		t.Fatalf("request is %s, want approved", state)
	}
}

// Saves state on request id, as an answer on the phone or in a terminal does.
func answerElsewhere(t *testing.T, id, state string) {
	t.Helper()
	rec, err := approval.Load(id)
	if err != nil {
		t.Fatal(err)
	}
	rec.State = state
	if err := approval.Save(rec); err != nil {
		t.Fatal(err)
	}
}
