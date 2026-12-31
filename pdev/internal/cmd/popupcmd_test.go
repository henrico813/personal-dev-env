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
	master, layout := queueTwoRequests(t)
	press := fmt.Sprintf("\x1b[<0;10;%dM", layout.ApproveTop)
	// Run the queue in the background; approvePopup returns once no
	// undismissed request is left.
	done := make(chan int, 1)
	go func() { done <- approvePopup(approvaltest.MakeRecordID("first")) }()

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
	second, err := approval.LoadRecord(approvaltest.MakeRecordID("second"))
	if err != nil {
		t.Fatal(err)
	}
	if second.State != approval.StatePending {
		t.Fatalf("second request = %#v; want pending", second)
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
	second, err = approval.LoadRecord(approvaltest.MakeRecordID("second"))
	if err != nil {
		t.Fatal(err)
	}
	if second.State != approval.StateApproved {
		t.Fatalf("second request = %#v; want approved", second)
	}
}

// Saves two pending requests, oldest first, and points the popup at a new
// pseudo-terminal. It returns the terminal's master side and the
// first request's button layout.
func queueTwoRequests(t *testing.T) (*os.File, terminal.Layout) {
	t.Helper()
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	now := time.Now()
	for i, name := range []string{"first", "second"} {
		rec := buildTrackerRecord(name, approval.StatePending)
		rec.Created = now.Add(time.Duration(i) * time.Second)
		rec.Workspace = "app"
		rec.SessionTitle = "fix login"
		rec.Card.Action = "merge"
		rec.Card.Target = "#" + fmt.Sprint(i+1)
		if err := rec.SaveChange(); err != nil {
			t.Fatal(err)
		}
	}
	master, tty := approvaltest.OpenPTY(t)
	approvaltest.SetPopupSize(t, tty, 37, 14)
	approvaltest.Replace(t, &popupIn, approvaltest.PopupTerminal(t, tty))
	approvaltest.Replace(t, &popupOut, tty)
	_, layout := terminal.PopupScreen(
		terminal.View{
			Request: &approval.Record{Card: approval.Card{Action: "merge", Target: "#1"}},
			Queue:   "1 of 2",
		},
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
	master, _ := queueTwoRequests(t)
	// Herdr passes the workspace only in the plugin context, as in this
	// trimmed copy from a real popup.
	t.Setenv("HERDR_PLUGIN_CONTEXT_JSON", `{"workspace_id":"w1G","workspace_label":"home-docs-stash","tab_id":"w1G:t1","focused_pane_id":"w1G:p1","invocation_source":"api","correlation_id":"plugin-pane"}`)
	done := make(chan int, 1)
	go func() { done <- approvePopup(approvaltest.MakeRecordID("first")) }()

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
func TestDismissedRequestStaysHidden(t *testing.T) {
	t.Setenv("XDG_STATE_HOME", t.TempDir())
	// The request was last changed an hour ago.
	saved := time.Now().Add(-time.Hour).Round(0)
	rec := buildTrackerRecord("dismissed", approval.StatePending)
	rec.Updated = saved
	if err := approval.Write(rec); err != nil {
		t.Fatal(err)
	}

	dismissRequest(rec.ID)

	if got := approval.Queued(); len(got) != 0 {
		t.Fatalf("visible pending = %d", len(got))
	}
	got := approval.Inbox()
	if len(got) != 1 || got[0].ID != rec.ID {
		t.Fatalf("inbox pending = %#v", got)
	}
	if !got[0].Updated.Equal(saved) {
		t.Errorf("dismissing moved the last change from %v to %v", saved, got[0].Updated)
	}
}

// An answer on the phone left the popup on a request that no longer waited.
// The popup must move to the next waiting request, and its first key must
// reach that request.
func TestPopupMovesOnKeepingNextKey(t *testing.T) {
	master, _ := queueTwoRequests(t)
	done := make(chan int, 1)
	go func() { done <- approvePopup(approvaltest.MakeRecordID("first")) }()
	approvaltest.ReadUntil(t, master, "1 of 2")

	// A phone answer comes after many checks, so let the first check pass.
	time.Sleep(1500 * time.Millisecond)
	answerElsewhere(t, approvaltest.MakeRecordID("first"), approval.StateApproved)
	approvaltest.ShownBeforeAnswer(t, master, "1 of 1", done)
	// Let the first popup's reader pass its 100 ms wait, so a read it left
	// behind would take the key below.
	time.Sleep(300 * time.Millisecond)
	// q dismisses the second request, which leaves nothing in the queue.
	approvaltest.WriteTerminal(t, master, "q")
	code := approvaltest.Receive(t, done)

	second, err := approval.LoadRecord(approvaltest.MakeRecordID("second"))
	if code != 0 || err != nil || !second.Dismissed {
		t.Fatalf("exit %d, second = %#v, %v; want exit 0 and second dismissed", code, second, err)
	}
}

// With no other request waiting, the popup must close once its request
// expires. Moving on must not dismiss or answer that request.
func TestPopupClosesUnsavedWhenRequestExpires(t *testing.T) {
	master, _ := queueTwoRequests(t)
	answerElsewhere(t, approvaltest.MakeRecordID("second"), approval.StateDeclined)
	done := make(chan int, 1)
	go func() { done <- approvePopup(approvaltest.MakeRecordID("first")) }()
	approvaltest.ReadUntil(t, master, "Typed:")

	// The first request was last changed five hours ago, past its expiry.
	first, err := approval.LoadRecord(approvaltest.MakeRecordID("first"))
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

	first, err = approval.LoadRecord(approvaltest.MakeRecordID("first"))
	if code != 0 || err != nil || first.State != approval.StatePending || first.Dismissed {
		t.Fatalf("exit %d, first = %#v, %v; want exit 0 and first pending, not dismissed", code, first, err)
	}
}

// Saves state on request id, as an answer on the phone or in a terminal does.
func answerElsewhere(t *testing.T, id, state string) {
	t.Helper()
	rec, err := approval.LoadRecord(id)
	if err != nil {
		t.Fatal(err)
	}
	rec.State = state
	if err := rec.SaveChange(); err != nil {
		t.Fatal(err)
	}
}

// After a decline the popup asks why. Enter saves the typed comment with the
// decline; an empty Enter skips it and still declines. Esc, which an arrow key
// also sends, must not skip.
func TestPopupDeclineSavesTypedComment(t *testing.T) {
	cases := []struct {
		name, keys, want string
	}{
		{name: "typed", keys: "  wrong base\r", want: "wrong base"},
		{name: "skipped", keys: "\r", want: ""},
		{name: "arrow key keeps text", keys: "wrong\x1b[D\r", want: "wrong"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			master, layout := queueTwoRequests(t)
			answerElsewhere(t, approvaltest.MakeRecordID("second"), approval.StateApproved)
			press := fmt.Sprintf("\x1b[<0;10;%dM", layout.DeclineTop)
			done := make(chan int, 1)
			go func() { done <- approvePopup(approvaltest.MakeRecordID("first")) }()
			approvaltest.ReadUntil(t, master, "Typed:")
			approvaltest.ShownBeforeAnswer(t, master, "Typed:", done)

			approvaltest.WriteTerminal(t, master, press)
			approvaltest.ShownBeforeAnswer(t, master, "tap DECLINE again to confirm", done)
			approvaltest.WriteTerminal(t, master, press)
			approvaltest.ShownBeforeAnswer(t, master, "Tell the agent why?", done)
			approvaltest.WriteTerminal(t, master, tc.keys)
			code := approvaltest.Receive(t, done)

			first, err := approval.LoadRecord(approvaltest.MakeRecordID("first"))
			if code != 0 || err != nil || first.State != approval.StateDeclined || first.Comment != tc.want {
				t.Fatalf("exit %d, first = %#v, %v; want declined with comment %q", code, first, err, tc.want)
			}
		})
	}
}

// The decline waits for the comment, so a phone answer can come first. The
// popup must then save nothing, or a decline typed late would look accepted.
func TestPopupCommentYieldsToAnswerElsewhere(t *testing.T) {
	master, layout := queueTwoRequests(t)
	answerElsewhere(t, approvaltest.MakeRecordID("second"), approval.StateApproved)
	press := fmt.Sprintf("\x1b[<0;10;%dM", layout.DeclineTop)
	done := make(chan int, 1)
	go func() { done <- approvePopup(approvaltest.MakeRecordID("first")) }()
	approvaltest.ReadUntil(t, master, "Typed:")
	approvaltest.ShownBeforeAnswer(t, master, "Typed:", done)
	approvaltest.WriteTerminal(t, master, press)
	approvaltest.ShownBeforeAnswer(t, master, "tap DECLINE again to confirm", done)
	approvaltest.WriteTerminal(t, master, press)
	approvaltest.ShownBeforeAnswer(t, master, "Tell the agent why?", done)

	answerElsewhere(t, approvaltest.MakeRecordID("first"), approval.StateApproved)
	code := approvaltest.Receive(t, done)

	first, err := approval.LoadRecord(approvaltest.MakeRecordID("first"))
	if code != 0 || err != nil || first.State != approval.StateApproved || first.Comment != "" {
		t.Fatalf("exit %d, first = %#v, %v; want approved with no comment", code, first, err)
	}
}
