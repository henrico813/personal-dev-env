package card

import (
	"encoding/json"
	"errors"
	"io"
	"path/filepath"
	"time"
)

// What the reader child reads, the notes that match Pattern, or the notes
// in Paths when Pattern is empty. A child started after a skip gets the
// paths still to read.
type NoteRequest struct {
	Pattern string   `json:"pattern"`
	Paths   []string `json:"paths"`
	CardKey string   `json:"card_key"` // with Pattern, keeps only notes named for this key
}

// One note named like a card, as the reader child read it. The child
// prints one per line.
type NoteRead struct {
	Path    string    `json:"path"`
	IsCard  bool      `json:"is_card"`
	Untyped bool      `json:"untyped"` // the frontmatter has a stage but no type
	Text    string    `json:"text"`    // the whole note, for a card only
	ModTime time.Time `json:"mod_time"`
	Error   string    `json:"error"` // why the read failed, or ""
}

// A note named like a card whose read gave no answer in time, so card
// left it out. The card key comes from the file name, so the card may
// still exist.
type SkippedNote struct {
	Path    string
	CardKey string
}

// What one read of the Projects folder found, in path order.
type Notes struct {
	Cards   []Card
	Untyped []string // file names of notes named like cards with a stage but no type
	Skipped []SkippedNote
}

// Reads the notes a request names. It returns the paths of notes that
// gave no answer apart from the reads, so one stuck note stops no command.
type NoteReader interface {
	ReadNotes(request NoteRequest) (reads []NoteRead, skipped []string, err error)
}

// Reads each note of the request and writes one JSON line per note to
// out. With a pattern, a first line lists the paths in the order their
// lines follow.
func WriteNoteReads(rules NameRules, request NoteRequest, out io.Writer) error {
	encoder := json.NewEncoder(out)
	paths := request.Paths
	if request.Pattern != "" {
		matched, err := filepath.Glob(request.Pattern)
		if err != nil {
			return err
		}
		paths = keepCardNames(rules, matched, request.CardKey)
		if err := encoder.Encode(paths); err != nil {
			return err
		}
	}
	for _, path := range paths {
		read, err := readCardNote(path)
		if err != nil {
			read = NoteRead{Path: path, Error: err.Error()}
		}
		if err := encoder.Encode(read); err != nil {
			return err
		}
	}
	return nil
}

// Keeps the paths whose file name holds a card key, and only cardKey when
// it is set. A plan's name can hold one too, so readCardNote checks the type.
func keepCardNames(rules NameRules, paths []string, cardKey string) []string {
	kept := []string{}
	for _, path := range paths {
		key, named := ReadCardKey(rules, filepath.Base(path))
		wanted := cardKey == "" || key == cardKey
		if named && wanted {
			kept = append(kept, path)
		}
	}
	return kept
}

// Sorts the child's reads into cards and untyped notes, and gives each
// skipped path its card key. A failed read fails the whole load.
func collectNotes(rules NameRules, reads []NoteRead, skipped []string) (Notes, error) {
	notes := Notes{Cards: []Card{}, Untyped: []string{}, Skipped: []SkippedNote{}}
	for _, read := range reads {
		if read.Error != "" {
			return Notes{}, errors.New(read.Error)
		}
		name := filepath.Base(read.Path)
		cardKey, _ := ReadCardKey(rules, name)
		switch {
		case read.IsCard:
			notes.Cards = append(notes.Cards, Card{
				Path:    read.Path,
				CardKey: cardKey,
				Text:    read.Text,
				ModTime: read.ModTime,
			})
		case read.Untyped:
			notes.Untyped = append(notes.Untyped, name)
		}
	}
	for _, path := range skipped {
		cardKey, _ := ReadCardKey(rules, filepath.Base(path))
		notes.Skipped = append(notes.Skipped, SkippedNote{Path: path, CardKey: cardKey})
	}
	return notes, nil
}
