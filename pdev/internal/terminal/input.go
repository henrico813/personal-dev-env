package terminal

import (
	"bufio"
	"errors"
	"fmt"
	"io"
	"os"
	"strings"
	"syscall"
	"time"
	"unsafe"

	"pdev/internal/approval"
)

// With reporting on, the terminal sends each tap or click to the program as
// text on its input, such as "\x1b[<0;10;9M" for a left-button press at column
// 10, row 9; the release ends in "m". These are xterm modes 1000 and 1006.
const (
	mouseReportingOn  = "\x1b[?1000h\x1b[?1006h"
	mouseReportingOff = "\x1b[?1000l\x1b[?1006l"
)

const (
	keyBackspace = 0x08
	keyEscape    = 0x1b
	keyDelete    = 0x7f
)

// Applies one key or tap, returning the choice, or ChoiceNone and whether to
// redraw; while settling, only q and g count.
func (v *View) handle(in popupInput, layout Layout, settling bool) (choice string, redraw bool) {
	switch b := in.b; {
	case b == keyEscape:
		// Esc also interrupts an OpenCode agent, and the popup takes the
		// keyboard when it opens, so an Esc meant for the agent dismissed a
		// request. Only q dismisses.
		if !in.isMouse {
			return approval.ChoiceNone, false
		}
		// A tap also sends a release. Counting it would confirm the button the
		// same tap just selected.
		if !in.mouse.press || in.mouse.button != 0 || settling {
			return approval.ChoiceNone, false
		}
		// A tap only selects a button and a second tap on it answers, because
		// accidental phone taps decided requests.
		hit := layout.hit(in.mouse.x, in.mouse.y)
		if hit != approval.ChoiceNone && hit == v.selected {
			return hit, false
		}
		v.selected, v.notice = hit, ""
		if hit == approval.ChoiceYes {
			v.notice = "tap APPROVE again to confirm"
		} else if hit == approval.ChoiceNo {
			v.notice = "tap DECLINE again to confirm"
		}
		return approval.ChoiceNone, true
	case b == '\r' || b == '\n':
		if settling {
			return approval.ChoiceNone, false
		}
		typed := strings.ToLower(v.typed)
		if typed == approval.ChoiceYes || typed == approval.ChoiceNo {
			return typed, false
		}
		v.typed, v.selected = "", ""
		v.notice = "Type yes or no, then Enter"
		return approval.ChoiceNone, true
	case b == 'q':
		return approval.ChoiceDismiss, false
	case b == 'g':
		return approval.ChoiceFocus, false
	case settling:
		// A popup that opens in front takes keys typed for an agent, and a
		// "no" kept from them would decline once the pause ends.
		return approval.ChoiceNone, false
	case b == keyBackspace || b == keyDelete:
		if len(v.typed) > 0 {
			v.typed = v.typed[:len(v.typed)-1]
		}
		v.notice, v.selected = "", ""
		return approval.ChoiceNone, true
	case b >= ' ' && b <= '~': // Printable ASCII.
		v.typed += string(b)
		// yes and no need only the last few keys; the cap keeps the Typed line short.
		if len(v.typed) > 8 {
			v.typed = v.typed[len(v.typed)-8:]
		}
		v.notice, v.selected = "", ""
		return approval.ChoiceNone, true
	}
	return approval.ChoiceNone, false
}

// One key, or an escape sequence and its parsed mouse report.
type popupInput struct {
	b       byte
	mouse   mouseReport
	isMouse bool
	err     error
}

// Sends one input for each request on want and stops when want closes.
func readPopupInput(in *os.File, want <-chan struct{}, inputs chan<- popupInput) {
	reader := bufio.NewReader(in)
	// Reads the rest of a tap report. A report cut short would block a plain
	// read, and the popup waits for this reader before it returns.
	next := func() (byte, error) {
		if reader.Buffered() == 0 && !waitForInput(in, want) {
			return 0, errPopupClosed
		}
		return reader.ReadByte()
	}
	for range want {
		if reader.Buffered() == 0 && !waitForInput(in, want) {
			return
		}
		var input popupInput
		input.b, input.err = reader.ReadByte()
		if input.err == nil && input.b == keyEscape {
			input.mouse, input.isMouse, input.err = readMouse(reader, next)
			if input.err == errPopupClosed {
				return
			}
		}
		select {
		case inputs <- input:
		case <-want:
			// The popup moved on while this was read, so it was meant for
			// the old request.
			return
		}
	}
}

// How long the reader of a closed popup may wait before it stops.
const inputPollInterval = 100 * time.Millisecond

// Returns true once the terminal has input to read, or false once the popup
// closes. A read left blocked after the popup moved on would take the next
// popup's first key or tap.
func waitForInput(in *os.File, want <-chan struct{}) bool {
	fd := int(in.Fd())
	wordBits := int(8 * unsafe.Sizeof(syscall.FdSet{}.Bits[0]))
	for {
		var readable syscall.FdSet
		readable.Bits[fd/wordBits] |= 1 << uint(fd%wordBits)
		timeout := syscall.NsecToTimeval(int64(inputPollInterval))
		ready, err := syscall.Select(fd+1, &readable, nil, nil, &timeout)
		select {
		case <-want:
			// Callers send on want only after they get the last input, so this
			// receive means want closed.
			return false
		default:
		}
		if ready > 0 || (err != nil && err != syscall.EINTR) {
			// On an error, ReadByte reports it to the popup.
			return true
		}
	}
}

type mouseReport struct {
	button, x, y int
	press        bool
}

// Returned by a read that stopped because the popup closed.
var errPopupClosed = errors.New("popup closed")

func readMouse(r *bufio.Reader, next func() (byte, error)) (mouseReport, bool, error) {
	var result mouseReport
	// A terminal sends a whole tap report at once, so an Esc with nothing
	// buffered behind it is the Esc key.
	if r.Buffered() == 0 {
		return result, false, nil
	}
	peek, err := r.Peek(1)
	if err != nil {
		return result, false, err
	}
	if peek[0] != '[' {
		return result, false, nil
	}
	if _, err := r.ReadByte(); err != nil {
		return result, false, err
	}
	a, err := next()
	if err != nil {
		return result, false, err
	}
	// A key such as Up, ESC [ A, is read as Esc, which the popup ignores. As
	// an error it closed the popup, and Up is OpenCode's history key.
	if a != '<' {
		return result, false, nil
	}
	var text []byte
	for {
		b, err := next()
		if err != nil {
			return result, false, err
		}
		if b == 'M' || b == 'm' {
			parts := strings.Split(string(text), ";")
			if len(parts) != 3 {
				return result, false, io.ErrUnexpectedEOF
			}
			_, _ = fmt.Sscanf(strings.Join(parts, " "), "%d %d %d", &result.button, &result.x, &result.y)
			result.press = b == 'M'
			return result, true, nil
		}
		text = append(text, b)
	}
}
