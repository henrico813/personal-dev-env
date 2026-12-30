package cmd

import (
	"bufio"
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os/exec"
	"strconv"
	"strings"
	"time"

	"github.com/spf13/cobra"

	"kanban/internal/card"
)

// How long card waits for one note before it skips the note. A read on
// the vault's network share can hang in the kernel, where no signal ends it.
const noteReadLimit = 5 * time.Second

// The hidden subcommand that reads notes for the card process that
// started it.
const readCommandName = "read"

// The most notes one read skips before it fails. Past that the whole
// share is likely stuck, and a list with many notes left out misleads.
const maxSkippedNotes = 3

// The child printed no line within the limit.
var errNoAnswer = errors.New("no answer")

// Reads notes in a child card process, one JSON line per note. A process
// stuck in a read cannot exit, so the parent never opens the notes it
// asks for and leaves such a child behind.
type childNoteReader struct {
	program string // this card program, run as "card read"
	limit   time.Duration
	errOut  io.Writer // gets one line per skipped note
}

// Reads the notes of request, and skips and names on errOut each note with
// no line within the limit. A new child reads the notes after a skip, and
// the read fails at maxSkippedNotes skips.
func (r childNoteReader) ReadNotes(request card.NoteRequest) ([]card.NoteRead, []string, error) {
	child, err := r.startChild(request)
	if err != nil {
		return nil, nil, err
	}
	// Only a child given a pattern lists the paths it reads.
	remaining := request.Paths
	if request.Pattern != "" {
		if err := child.readLine(r.limit, &remaining); err != nil {
			child.stop()
			return nil, nil, fmt.Errorf("cannot list %s: %w", request.Pattern, err)
		}
	}
	reads, skipped := []card.NoteRead{}, []string{}
	for len(remaining) > 0 {
		var read card.NoteRead
		err := child.readLine(r.limit, &read)
		switch {
		case err == nil:
			reads = append(reads, read)
			remaining = remaining[1:]
		case errors.Is(err, errNoAnswer):
			child.stop()
			skipped = append(skipped, remaining[0])
			_, _ = fmt.Fprintf(
				r.errOut,
				"card: skipped %q: no answer in %s\n",
				remaining[0],
				r.limit,
			)
			if len(skipped) == maxSkippedNotes {
				return nil, nil, fmt.Errorf("the vault gives no answer; skipped %s", quotePaths(skipped))
			}
			remaining = remaining[1:]
			if len(remaining) == 0 {
				return reads, skipped, nil
			}
			if child, err = r.startChild(card.NoteRequest{Paths: remaining}); err != nil {
				return nil, nil, err
			}
		default:
			child.stop()
			return nil, nil, err
		}
	}
	child.stop()
	return reads, skipped, nil
}

// Joins paths as "A", "B", "C" for an error message.
func quotePaths(paths []string) string {
	quoted := make([]string, len(paths))
	for i, path := range paths {
		quoted[i] = strconv.Quote(path)
	}
	return strings.Join(quoted, ", ")
}

// One running "card read" and the lines it prints.
type readerChild struct {
	command *exec.Cmd
	stdout  io.Closer
	stderr  *bytes.Buffer // read only after command.Wait
	lines   chan []byte   // closed when the child's output ends
}

// Starts "card read" with request on its stdin. Its stderr goes to a
// buffer, so a stuck child holds no pipe of the caller of card.
func (r childNoteReader) startChild(request card.NoteRequest) (*readerChild, error) {
	encoded, err := json.Marshal(request)
	if err != nil {
		return nil, err
	}
	command := exec.Command(r.program, readCommandName)
	command.Stdin = bytes.NewReader(encoded)
	stderr := &bytes.Buffer{}
	command.Stderr = stderr
	stdout, err := command.StdoutPipe()
	if err != nil {
		return nil, err
	}
	if err := command.Start(); err != nil {
		return nil, fmt.Errorf("cannot start the note reader: %w", err)
	}
	lines := make(chan []byte)
	go sendLines(stdout, lines)
	child := &readerChild{
		command: command,
		stdout:  stdout,
		stderr:  stderr,
		lines:   lines,
	}
	return child, nil
}

// Sends each line the child prints, and closes lines when its output ends.
func sendLines(stdout io.Reader, lines chan<- []byte) {
	defer close(lines)
	reader := bufio.NewReader(stdout)
	for {
		line, err := reader.ReadBytes('\n')
		if err != nil {
			return
		}
		lines <- line
	}
}

// Decodes the child's next line into value. It returns errNoAnswer when
// no line comes within limit, and the child's own error when it ended.
func (c *readerChild) readLine(limit time.Duration, value any) error {
	select {
	case line, open := <-c.lines:
		if !open {
			return c.explainEnd()
		}
		return json.Unmarshal(line, value)
	case <-time.After(limit):
		return errNoAnswer
	}
}

// Waits for a child whose output ended early and returns why it ended,
// such as a names.toml it could not read.
func (c *readerChild) explainEnd() error {
	err := c.command.Wait()
	if message := strings.TrimSpace(c.stderr.String()); message != "" {
		return errors.New(strings.TrimPrefix(message, "card: "))
	}
	if err != nil {
		return fmt.Errorf("the note reader failed: %w", err)
	}
	return errors.New("the note reader ended early")
}

// Kills the child and closes its pipe without waiting for it, since a
// child stuck in a read never exits.
func (c *readerChild) stop() {
	_ = c.command.Process.Kill()
	_ = c.stdout.Close()
}

// Builds the hidden "card read", which childNoteReader starts. It reads
// one card.NoteRequest as JSON on stdin.
func newReadCommand(e *env) *cobra.Command {
	return &cobra.Command{
		Use:    readCommandName,
		Short:  "read notes for the card process that started it",
		Hidden: true,
		Args:   requireArgs(),
		RunE: func(command *cobra.Command, _ []string) error {
			rules, err := loadNameRules(e)
			if err != nil {
				return err
			}
			var request card.NoteRequest
			if err := json.NewDecoder(command.InOrStdin()).Decode(&request); err != nil {
				return fmt.Errorf("cannot read the note request: %w", err)
			}
			return card.WriteNoteReads(rules, request, command.OutOrStdout())
		},
	}
}
