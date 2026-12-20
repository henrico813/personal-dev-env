package approval

// A request record that the popup, StartMoshi and StartRunner read and
// save. *Record implements it.
type Saved interface {
	// The fields every request saves. StartMoshi, StartRunner and
	// SaveKeepingAge change them in place, so write must save them.
	Common() *Shared
	Card() Card
	// Saves the request with its Updated time as given.
	write() error
}

func (rec *Record) Common() *Shared { return &rec.Shared }

func (rec *Record) Card() Card { return BuildPRCard(*rec) }

func (rec *Record) write() error { return Write(*rec) }
