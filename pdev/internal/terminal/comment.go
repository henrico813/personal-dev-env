package terminal

import (
	"io"
	"os"
	"os/signal"
	"strings"
	"syscall"
	"time"
	"unicode/utf8"
)

// The agent reads the comment in one stderr line, so it stays short.
const CommentLimit = 200

// AskComment shows the screen after a decline in the popup, where the user may
// type why. Enter returns the text, trimmed; Enter with nothing typed or a tap
// on SKIP returns "". Esc does nothing, since arrow keys arrive as Esc too.
// gone is true once stillWaiting reports false, as after a phone answer.
func AskComment(in *os.File, out io.Writer, stillWaiting func() bool) (comment string, gone bool, err error) {
	_, leave, err := enterPopup(in, out)
	if err != nil {
		return "", false, err
	}
	defer leave()
	// Registered before the first draw, so a resize right after it is not lost.
	resize := make(chan os.Signal, 1)
	signal.Notify(resize, syscall.SIGWINCH)
	defer signal.Stop(resize)
	var typed []byte
	skipRow := 0
	draw := func() {
		cols, rows := terminalSize(in)
		lines := commentScreen(string(typed), cols, rows)
		skipRow = len(lines)
		drawLines(out, lines)
	}
	draw()
	want := make(chan struct{})
	inputs := make(chan popupInput)
	// The popup's queue reads the same terminal next, so the reader must have
	// stopped before this returns; that takes at most inputPollInterval.
	stopped := make(chan struct{})
	defer func() {
		close(want)
		<-stopped
	}()
	go func() {
		defer close(stopped)
		readPopupInput(in, want, inputs)
	}()
	checks := time.NewTicker(requestCheckInterval)
	defer checks.Stop()
	for {
		want <- struct{}{}
		var input popupInput
		for waiting := true; waiting; {
			select {
			case input = <-inputs:
				waiting = false
			case <-resize:
				draw()
			case <-checks.C:
				if !stillWaiting() {
					return "", true, nil
				}
			}
		}
		if input.err != nil {
			return "", false, input.err
		}
		switch b := input.b; {
		case input.isMouse:
			// A tap elsewhere may only bring up the phone's keyboard.
			if input.mouse.press && input.mouse.button == 0 && input.mouse.y == skipRow {
				return "", false, nil
			}
			continue
		case b == keyEscape:
			continue
		case b == '\r' || b == '\n':
			return strings.TrimSpace(strings.ToValidUTF8(string(typed), "")), false, nil
		case b == keyBackspace || b == keyDelete:
			typed = dropLastRune(typed)
		case b >= ' ':
			// Bytes from 0x80 up are parts of a UTF-8 character, such as one
			// typed on a phone keyboard.
			if utf8.RuneCount(append(typed, b)) <= CommentLimit {
				typed = append(typed, b)
			}
		default:
			continue
		}
		draw()
	}
}

// dropLastRune removes the last character, or a partly typed one.
func dropLastRune(typed []byte) []byte {
	if len(typed) == 0 {
		return typed
	}
	_, size := utf8.DecodeLastRune(typed)
	return typed[:len(typed)-size]
}

// commentScreen wraps the typed text over the rows left between the prompt
// and the key hint, showing its end when it does not fit.
func commentScreen(typed string, cols, rows int) []string {
	cols, rows = max(cols, 1), max(rows, 1)
	screen := []string{"Declined. Tell the agent why?", "(optional, shown on its rerun)", ""}
	var wrapped []string
	text := []rune(visibleScreenText(typed) + "_")
	for len(text) > cols {
		wrapped = append(wrapped, string(text[:cols]))
		text = text[cols:]
	}
	wrapped = append(wrapped, string(text))
	room := max(rows-len(screen)-3, 1)
	if len(wrapped) > room {
		wrapped = wrapped[len(wrapped)-room:]
	}
	screen = append(screen, wrapped...)
	screen = append(screen, "", "Enter: send; empty Enter: skip", "[ SKIP ]")
	for i := range screen {
		screen[i] = clip(screen[i], cols)
	}
	return screen[:min(len(screen), rows)]
}
