package terminal

import (
	"testing"

	"pdev/internal/approval"
)

// Accidental phone taps decided two requests, so one tap only selects a button
// and a second tap on it, not its release, answers. For 2 s after a request
// appears, taps and keys are ignored while "one moment..." shows.
func TestPopupAppliesTapAndSettleRules(t *testing.T) {
	_, layout := PopupScreen(View{Request: &approval.Record{}}, 37, 14)
	press := popupInput{b: keyEscape, isMouse: true, mouse: mouseReport{x: 10, y: layout.ApproveTop, press: true}}
	release := popupInput{b: keyEscape, isMouse: true, mouse: mouseReport{x: 10, y: layout.ApproveTop}}
	declinePress := popupInput{b: keyEscape, isMouse: true, mouse: mouseReport{x: 10, y: layout.DeclineTop, press: true}}
	typedYes := []popupInput{{b: 'y'}, {b: 'e'}, {b: 's'}, {b: '\r'}}
	// "yess", Backspace, then Enter, so both editing keys run during the pause.
	correctedYes := []popupInput{{b: 'y'}, {b: 'e'}, {b: 's'}, {b: 's'}, {b: keyBackspace}, {b: '\r'}}
	cases := []struct {
		name     string
		settling bool
		inputs   []popupInput
		want     string // The choice after the last input; earlier inputs must give none.
	}{
		{name: "second tap answers", inputs: []popupInput{press, press}, want: approval.ChoiceYes},
		{name: "switch to decline", inputs: []popupInput{press, declinePress, declinePress}, want: approval.ChoiceNo},
		{name: "release does not confirm", inputs: []popupInput{press, release}, want: approval.ChoiceNone},
		{name: "settling ignores taps", settling: true, inputs: []popupInput{press, press}, want: approval.ChoiceNone},
		{name: "Enter answers typed yes", inputs: typedYes, want: approval.ChoiceYes},
		{name: "settling ignores Enter", settling: true, inputs: correctedYes, want: approval.ChoiceNone},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			// AskPopup shows the pause notice when the popup opens.
			v := &View{}
			if tc.settling {
				v.notice = SettleNotice
			}

			got := approval.ChoiceNone
			for i, input := range tc.inputs {
				if got != approval.ChoiceNone {
					t.Fatalf("answered %q before input %d", got, i)
				}
				got, _ = v.handle(input, layout, tc.settling)
				if tc.settling && v.notice != SettleNotice {
					t.Fatalf("notice after input %d = %q, want %q", i, v.notice, SettleNotice)
				}
			}

			if got != tc.want {
				t.Fatalf("choice = %q, want %q", got, tc.want)
			}
		})
	}
}

// A popup that opened in front of a user typing to an agent declined two
// requests nobody declined. Keys typed during the pause must not count once
// it ends, so "no" typed then and Enter after it answers nothing.
func TestPopupDropsKeysTypedWhileSettling(t *testing.T) {
	_, layout := PopupScreen(View{Request: &approval.Record{}}, 37, 14)
	v := &View{notice: SettleNotice}
	v.handle(popupInput{b: 'n'}, layout, true)
	v.handle(popupInput{b: 'o'}, layout, true)

	got, _ := v.handle(popupInput{b: '\r'}, layout, false)

	if got != approval.ChoiceNone {
		t.Fatalf("Enter after the pause answered %q from keys typed during it", got)
	}
}
