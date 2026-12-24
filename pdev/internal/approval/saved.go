package approval

// A request record that the popup, StartMoshi and StartRunner read and
// change in place through SharedFields. *Record implements it.
type Saved interface {
	SharedFields() *Shared
	BuildCard() Card
	// Saves the request, with each change made through SharedFields, and
	// its Updated time as given.
	writeFile() error
}

func (rec *Record) SharedFields() *Shared { return &rec.Shared }

func (rec *Record) BuildCard() Card { return BuildPRCard(*rec) }

func (rec *Record) writeFile() error { return Write(*rec) }
