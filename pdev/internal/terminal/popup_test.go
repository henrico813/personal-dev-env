package terminal

import (
	"fmt"
	"os"
	"slices"
	"strings"
	"syscall"
	"testing"
	"unicode/utf8"

	"pdev/internal/approval"
	"pdev/internal/approvaltest"
)

// A tap answers only on the rows of the APPROVE and DECLINE buttons, so the
// rows the screen draws and the rows a tap is checked against must agree, and
// every line must fit. In live testing Herdr 0.9.1 gave the popup 37x14 inside
// its 40x16 border, where buttons are two rows tall. A shorter popup gets
// one-row buttons, where a one-row mistake would make a tap on a button miss.
func TestPopupScreenFitsHerdrPane(t *testing.T) {
	rec := &approval.Record{
		ID: "123456789",
		Card: approval.Card{
			Action: "PR approval",
			Full:   strings.Repeat("request text that must be clipped ", 4),
			Risk:   approval.RiskNormal,
			Phone:  approval.PhoneAsk,
		},
	}
	for _, size := range []struct{ cols, rows int }{{37, 14}, {40, 16}, {37, 10}} {
		lines, layout := PopupScreen(
			View{Request: rec, Queue: "1 of 1"},
			size.cols,
			size.rows,
		)

		if len(lines) != size.rows {
			t.Fatalf("%dx%d rendered %d rows", size.cols, size.rows, len(lines))
		}
		for _, line := range lines {
			if len(line) > size.cols {
				t.Fatalf("%dx%d line exceeded columns: %q", size.cols, size.rows, line)
			}
		}
		if strings.Count(strings.Join(lines, "\n"), "v: full; g: focus; q: dismiss") != 1 {
			t.Fatal("dismiss hint was not shown once")
		}
		for label, want := range map[string]string{"[ APPROVE ]": "yes", "[ DECLINE ]": "no"} {
			row := slices.IndexFunc(lines, func(line string) bool { return strings.Contains(line, label) })
			if row < 0 {
				t.Fatalf("%dx%d did not draw %s", size.cols, size.rows, label)
			}
			if got := layout.hit(1, row+1); got != want {
				t.Errorf("%dx%d tap on %s at row %d = %q, want %q", size.cols, size.rows, label, row+1, got, want)
			}
		}
	}
}

// The approver decides on the text that will be posted. In live testing the
// 37x14 popup first showed the ID, time, and command lines of the full
// approval text instead of the title and body. Later the context lines
// (repository, Herdr session, PR title) filled its three request rows, so a
// comment's body and an edit's changed lines were not shown at all. With
// two-row buttons, the six rows below the first line hold the three context
// lines and three lines of the body.
func TestPopupShowsPostedTextBesideContext(t *testing.T) {
	context := approval.Record{
		Workspace:    "app",
		SessionTitle: "review login fix",
		Card: approval.Card{
			Target:  "#12",
			Where:   "octo/app",
			Subject: "Fix login timeout",
			Full:    "id: long\ntime: long\ncommand: long\nbody: long",
			Risk:    approval.RiskNormal,
			Phone:   approval.PhoneAsk,
		},
	}
	comment := context
	comment.Card.Action = "comment"
	comment.Card.Preview.Text = "first body line\nsecond body line\nthird body line"
	edit := context
	edit.Card.Action = "edit"
	edit.Card.Subject = "New title"
	edit.Card.Preview.Text = "-Old title\n+New title"
	edit.Card.Full = "Changes from the current pull request\nTitle:\n-Old title\n+New title\n"
	cases := []struct {
		name string
		rec  approval.Record
		want []string
	}{
		{name: "comment", rec: comment, want: []string{"comment #12", "octo/app", "app / review login fix", "Fix login timeout",
			"first body line", "second body line", "third body line"}},
		{name: "edit", rec: edit, want: []string{"edit #12", "octo/app", "app / review login fix", "New title", "-Old title", "+New title"}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			lines, _ := PopupScreen(
				View{Request: &tc.rec, Queue: "1 of 1"},
				37,
				14,
			)

			rendered := strings.Join(lines, "\n")
			for _, want := range tc.want {
				if !strings.Contains(rendered, want) {
					t.Fatalf("popup missing %q:\n%s", want, rendered)
				}
			}
		})
	}
}

// Each tool fills its own card, as the tracker here does. Its popup puts the
// tool before the action and "!" before the queue for high risk, then where,
// who asked, the subject and the preview fields.
func TestPopupDrawsTrackerCard(t *testing.T) {
	card := approval.Card{
		Tool:    "Tracker",
		Action:  "create issue",
		Where:   "demo tracker",
		Subject: "Save button does nothing",
		Preview: approval.Preview{
			Fields: [][2]string{
				{"Type", "Bug"},
				{"Steps", "1. Click Save"},
			},
		},
		Full:  "full issue text",
		Risk:  approval.RiskHigh,
		Phone: approval.PhoneAsk,
	}
	rec := &approval.Record{Card: card, Workspace: "app", SessionTitle: "fix login"}

	lines, _ := PopupScreen(View{Request: rec, Queue: "1 of 2"}, 37, 14)

	want := []string{
		"Tracker: create issue        ! 1 of 2",
		"demo tracker",
		"app / fix login",
		"Save button does nothing",
		"Type: Bug",
		"Steps: 1. Click Save",
	}
	if !slices.Equal(lines[:6], want) {
		t.Errorf("rows 1 to 6 = %q, want %q", lines[:6], want)
	}
}

// Titles can contain characters such as é that take more than one byte.
// Cutting a long title by bytes split such a character and drew invalid text,
// so lines are cut by character.
func TestPopupClipsWithoutSplittingCharacters(t *testing.T) {
	card := approval.Card{Action: "create PR", Subject: strings.Repeat("é", 60)}

	lines, _ := PopupScreen(View{Request: &approval.Record{Card: card}, Queue: "1 of 1"}, 37, 14)

	for _, line := range lines {
		if !utf8.ValidString(line) || utf8.RuneCountInString(line) > 37 {
			t.Fatalf("line %q is invalid or wider than 37 characters", line)
		}
	}
	if want := strings.Repeat("é", 37); !slices.Contains(lines, want) {
		t.Fatalf("lines %q do not contain the clipped title", lines)
	}
}

// Control characters in a card, such as ESC [2J (clear the screen), must show
// as text. Otherwise an agent or a tool could wipe the popup or draw a
// different request over it.
func TestPopupEscapesControlText(t *testing.T) {
	card := approval.Card{Preview: approval.Preview{Text: "title\x1b[2J\rbody\u009bend"}}

	lines, _ := PopupScreen(View{Request: &approval.Record{Card: card}, Queue: "1 of 1"}, 40, 16)

	rendered := strings.Join(lines, "\n")
	if strings.ContainsAny(rendered, "\x1b\r\u009b") || !strings.Contains(rendered, "^[") || !strings.Contains(rendered, "^M") || !strings.Contains(rendered, "\\u009b") {
		t.Fatalf("rendered = %q", rendered)
	}
}

// A request whose card shows action and the full text "command".
func buildCommandRecord(action string) *approval.Record {
	return &approval.Record{
		Card: approval.Card{
			Action: action,
			Full:   "command",
			Risk:   approval.RiskNormal,
			Phone:  approval.PhoneAsk,
		},
	}
}

// The program asks Herdr to put the keyboard on the popup when it opens, so a
// yes and Enter typed for another terminal just before could land in it and
// approve. Input typed before the popup is drawn must be thrown away.
func TestPopupDiscardsEarlyInput(t *testing.T) {
	// A pseudo-terminal is a fake terminal: the popup reads keys from and draws
	// on terminal, and the test types into and reads the screen from master.
	master, terminal := approvaltest.OpenPTY(t)
	approvaltest.SetPopupSize(t, terminal, 37, 14)
	// Type yes before the popup starts; it must be discarded.
	if _, err := master.WriteString("yes\n"); err != nil {
		t.Fatal(err)
	}
	// Start the popup in the background; it blocks until it gets an answer.
	result := make(chan string, 1)
	go func() {
		choice, _ := AskPopup(
			approvaltest.PopupTerminal(t, terminal),
			terminal,
			buildCommandRecord("PR approval"),
			"1 of 1",
			0,
			nil,
		)
		result <- choice
	}()
	// Wait for the draw, so the answer below arrives after the early input is
	// thrown away.
	approvaltest.ReadUntil(t, master, "Typed:")

	if _, err := master.WriteString("no\n"); err != nil {
		t.Fatal(err)
	}

	if got := approvaltest.Receive(t, result); got != "no" {
		t.Fatalf("answer %q", got)
	}
}

// q must close the popup and leave the request waiting. In live testing q
// was ignored, so users could not close the popup without approving or
// declining.
func TestPopupDismissesWithoutAnswer(t *testing.T) {
	// Run the popup on a pseudo-terminal at Herdr's size; see
	// TestPopupDiscardsEarlyInput.
	master, terminal := approvaltest.OpenPTY(t)
	approvaltest.SetPopupSize(t, terminal, 37, 14)
	result := make(chan string, 1)
	go func() {
		choice, _ := AskPopup(
			approvaltest.PopupTerminal(t, terminal),
			terminal,
			buildCommandRecord("PR approval"),
			"1 of 1",
			0,
			nil,
		)
		result <- choice
	}()
	// Wait for the draw; a key sent earlier would be discarded as early input.
	approvaltest.ReadUntil(t, master, "Typed:")

	if _, err := master.WriteString("q"); err != nil {
		t.Fatal(err)
	}

	if got := approvaltest.Receive(t, result); got != approval.ChoiceDismiss {
		t.Fatalf("answer %q", got)
	}
}

// Esc interrupts an OpenCode agent and Up recalls its history, and the popup
// takes the keyboard when it opens. An Esc meant for the agent once
// dismissed a request, which then sat unseen for half an hour, and Up,
// ESC [ A, closed the popup. Both keys must leave the popup open.
func TestPopupIgnoresEscKey(t *testing.T) {
	for _, tc := range []struct{ name, key string }{
		{"esc", "\x1b"},
		{"up-arrow", "\x1b[A"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			// Run the popup on a pseudo-terminal at Herdr's size; see
			// TestPopupDiscardsEarlyInput.
			master, terminal := approvaltest.OpenPTY(t)
			approvaltest.SetPopupSize(t, terminal, 37, 14)
			result := make(chan string, 1)
			go func() {
				choice, _ := AskPopup(
					approvaltest.PopupTerminal(t, terminal),
					terminal,
					buildCommandRecord("PR approval"),
					"1 of 1",
					0,
					nil,
				)
				result <- choice
			}()
			// Wait for the draw; a key sent earlier would be discarded as early input.
			approvaltest.ReadUntil(t, master, "Typed:")

			// The key, then a typed no, which answers only if the popup is still open.
			if _, err := master.WriteString(tc.key + "no\n"); err != nil {
				t.Fatal(err)
			}

			if got := approvaltest.Receive(t, result); got != approval.ChoiceNo {
				t.Fatalf("answer %q, want %q", got, approval.ChoiceNo)
			}
		})
	}
}

// Approving takes the whole word yes, because an earlier version approved on
// one stray key. In live testing a user typed y and Enter several times and
// saw nothing happen; the popup must refuse y and say what to type.
func TestPopupRejectsLoneY(t *testing.T) {
	// Run the popup on a pseudo-terminal at Herdr's size; see
	// TestPopupDiscardsEarlyInput.
	master, terminal := approvaltest.OpenPTY(t)
	approvaltest.SetPopupSize(t, terminal, 37, 14)
	result := make(chan string, 1)
	go func() {
		choice, _ := AskPopup(
			approvaltest.PopupTerminal(t, terminal),
			terminal,
			buildCommandRecord("PR approval"),
			"1 of 1",
			0,
			nil,
		)
		result <- choice
	}()
	// Wait for the draw; a key sent earlier would be discarded as early input.
	approvaltest.ReadUntil(t, master, "Typed:")

	if _, err := master.WriteString("y\n"); err != nil {
		t.Fatal(err)
	}

	// The hint proves y was refused without an answer; q then ends the popup
	// so the test can check that nothing was chosen.
	approvaltest.ReadUntil(t, master, "Type yes or no, then Enter")
	if _, err := master.WriteString("q"); err != nil {
		t.Fatal(err)
	}
	if got := approvaltest.Receive(t, result); got != approval.ChoiceDismiss {
		t.Fatalf("answer %q", got)
	}
}

// Tapping APPROVE is the main way to answer in the popup. Herdr passes each
// tap to the popup as text on its keyboard input, a press and then a
// release. The first tap must only select the button, even though it also
// sends a release, and the second tap must approve.
func TestPopupTapApproves(t *testing.T) {
	// Run the popup on a pseudo-terminal at Herdr's size; see
	// TestPopupDiscardsEarlyInput.
	master, terminal := approvaltest.OpenPTY(t)
	approvaltest.SetPopupSize(t, terminal, 37, 14)
	// Find the APPROVE rows the popup will draw at this size.
	_, layout := PopupScreen(View{Request: buildCommandRecord("PR approval")}, 37, 14)
	result := make(chan string, 1)
	go func() {
		choice, _ := AskPopup(
			approvaltest.PopupTerminal(t, terminal),
			terminal,
			buildCommandRecord("PR approval"),
			"1 of 1",
			0,
			nil,
		)
		result <- choice
	}()
	// Wait for the draw before tapping, or the tap is discarded as early input.
	approvaltest.ReadUntil(t, master, "Typed:")
	// A left-button press and release on the APPROVE row:
	// ESC [<button;column;row, ending in M for press and m for release.
	tap := fmt.Sprintf("\x1b[<0;10;%dM\x1b[<0;10;%dm", layout.ApproveTop, layout.ApproveTop)

	approvaltest.WriteTerminal(t, master, tap)
	approvaltest.ShownBeforeAnswer(t, master, "tap APPROVE again to confirm", result)
	approvaltest.WriteTerminal(t, master, tap)

	if got := approvaltest.Receive(t, result); got != approval.ChoiceYes {
		t.Fatalf("answer %q", got)
	}
}

// The popup spends its time waiting for a tap. A resize must redraw it at
// once, or the buttons stay drawn where taps no longer hit them.
func TestPopupRedrawsWhenResized(t *testing.T) {
	// Run the popup on a pseudo-terminal at Herdr's size; see
	// TestPopupDiscardsEarlyInput. Start it in the background and wait for
	// its first draw.
	master, terminal := approvaltest.OpenPTY(t)
	approvaltest.SetPopupSize(t, terminal, 37, 14)
	result := make(chan string, 1)
	go func() {
		choice, _ := AskPopup(
			approvaltest.PopupTerminal(t, terminal),
			terminal,
			buildCommandRecord("create PR"),
			"1 of 1",
			0,
			nil,
		)
		result <- choice
	}()
	approvaltest.ReadUntil(t, master, "Typed:")

	// Grow the terminal and send the resize signal, as a terminal does. The
	// popup runs in this process, so the signal goes to the test itself.
	approvaltest.SetPopupSize(t, terminal, 60, 20)
	if err := syscall.Kill(os.Getpid(), syscall.SIGWINCH); err != nil {
		t.Fatal(err)
	}

	// At 60 columns the buttons are centered 24 columns in, not 13.
	approvaltest.ShownBeforeAnswer(t, master, strings.Repeat(" ", 24)+"[ APPROVE ]", result)
	approvaltest.WriteTerminal(t, master, "q")
	approvaltest.Receive(t, result)
}
