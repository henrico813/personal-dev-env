package cmd

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"syscall"
	"testing"
	"time"

	"kanban/internal/card"
)

// Lets the test binary stand in for card, since childNoteReader runs its
// own program as "card read".
func TestMain(m *testing.M) {
	if len(os.Args) == 2 && os.Args[1] == readCommandName {
		os.Exit(Main(os.Args))
	}
	os.Exit(m.Run())
}

// A note whose read never ends, as on a stuck network share, must cost
// one limit, and the cards after it must still load. One such note froze
// every card command, and the hub that runs them.
func TestLoadNotesSkipsNoteThatHangs(t *testing.T) {
	// A project folder with two cards around a FIFO with no writer, whose
	// open blocks until the child is killed.
	project := filepath.Join(t.TempDir(), "Demo")
	if err := os.Mkdir(project, 0o755); err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"DEMO-001 First.md", "DEMO-003 Last.md"} {
		text := "---\ntype: card\nstage: todo\n---\n"
		if err := os.WriteFile(filepath.Join(project, name), []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	stuck := filepath.Join(project, "DEMO-002 Stuck.md")
	if err := syscall.Mkfifo(stuck, 0o644); err != nil {
		t.Fatal(err)
	}
	var errOut bytes.Buffer
	projects := newChildReaderProjects(
		t,
		filepath.Dir(project),
		2*time.Second,
		&errOut,
	)

	notes, err := card.LoadNotes(projects)

	if err != nil {
		t.Fatalf("LoadNotes() error = %v", err)
	}
	keys := []string{}
	for _, c := range notes.Cards {
		keys = append(keys, c.CardKey)
	}
	if want := []string{"DEMO-001", "DEMO-003"}; !slices.Equal(keys, want) {
		t.Errorf("LoadNotes() cards = %v, want %v", keys, want)
	}
	wantSkipped := []card.SkippedNote{{Path: stuck, CardKey: "DEMO-002"}}
	if !slices.Equal(notes.Skipped, wantSkipped) {
		t.Errorf("LoadNotes() skipped = %v, want %v", notes.Skipped, wantSkipped)
	}
	wantLine := fmt.Sprintf("card: skipped %q: no answer in 2s\n", stuck)
	if errOut.String() != wantLine {
		t.Errorf("stderr = %q, want %q", errOut.String(), wantLine)
	}
}

// Three stuck notes in one read mean the whole share has stopped
// answering, so the read must fail and name them all. A list with many
// notes left out would let the hub act on a board that is mostly missing.
func TestLoadNotesFailsAfterThreeSkips(t *testing.T) {
	project := filepath.Join(t.TempDir(), "Demo")
	if err := os.Mkdir(project, 0o755); err != nil {
		t.Fatal(err)
	}
	stuck := []string{
		filepath.Join(project, "DEMO-001 A.md"),
		filepath.Join(project, "DEMO-002 B.md"),
		filepath.Join(project, "DEMO-003 C.md"),
	}
	for _, path := range stuck {
		if err := syscall.Mkfifo(path, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	var errOut bytes.Buffer
	projects := newChildReaderProjects(
		t,
		filepath.Dir(project),
		time.Second,
		&errOut,
	)

	_, err := card.LoadNotes(projects)

	want := fmt.Sprintf(
		"the vault gives no answer; skipped %q, %q, %q",
		stuck[0],
		stuck[1],
		stuck[2],
	)
	if got := fmt.Sprint(err); got != want {
		t.Errorf("LoadNotes() error = %s, want %q", got, want)
	}
}

// Projects in dir whose notes a "card read" child reads, with limit per
// note and skipped notes named on errOut.
func newChildReaderProjects(
	t *testing.T,
	dir string,
	limit time.Duration,
	errOut *bytes.Buffer,
) card.Projects {
	t.Helper()
	// The child reads the naming rules from PDE_NAMES_FILE, as card does.
	namesFile, err := filepath.Abs("../../../chezmoi/dot_config/pde/names.toml")
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("PDE_NAMES_FILE", namesFile)
	rules, err := card.ReadNameRules(namesFile)
	if err != nil {
		t.Fatal(err)
	}
	program, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	return card.Projects{
		Dir:    dir,
		Rules:  rules,
		Reader: childNoteReader{program: program, limit: limit, errOut: errOut},
	}
}
