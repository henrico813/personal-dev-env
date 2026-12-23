package approval

// A saved request that the popup, StartMoshi, StartRunner and RunApproved read
// and save, as an *Envelope or as the *Record that Load returns. StartMoshi and
// StartRunner work only for a GitHub request, since SaveKeepingAge reads the
// stored time with Load.
type Saved interface {
	// The fields every request saves. StartMoshi, StartRunner and
	// SaveKeepingAge change them in place, so write must save them.
	Common() *Shared
	Card() Card
	Tool() string // The registry name, such as "github".
	// The program that runs the request once approved, such as "pde-gh".
	RunnerName() string
	// What the Runner gets. An error, such as a payload that fails its hash,
	// leaves the request approved and runs nothing.
	RunInput() (RunInput, error)
	SetResult(res RunResult) // Copies the run's result into the request.
	// Saves a change and restarts the four-hour expiry.
	Save() error
	// Saves the request with its Updated time as given.
	write() error
}

func (rec *Record) Common() *Shared { return &rec.Shared }

func (rec *Record) Card() Card { return BuildPRCard(*rec) }

func (rec *Record) Tool() string { return GitHubTool }

func (rec *Record) RunnerName() string { return "pde-gh" }

// Keeps only Exit and Output, since a Record has no other result field.
func (rec *Record) SetResult(res RunResult) { rec.Exit, rec.Output = res.Exit, res.Output }

func (rec *Record) Save() error { return Save(*rec) }

func (rec *Record) write() error { return Write(*rec) }
