package approval

// A saved request that the popup, StartMoshi, StartRunner and RunApproved read
// and change in place through SharedFields, as an *Envelope or as the *Record
// that Load returns. StartMoshi and StartRunner work only for a GitHub request,
// since SaveKeepingAge reads the stored time with Load.
type Saved interface {
	SharedFields() *Shared
	BuildCard() Card
	Tool() string // The registry name, such as "github".
	// The program that runs the request once approved, such as "pde-gh".
	RunnerName() string
	// What the Runner gets. An error, such as a payload that fails its hash,
	// leaves the request approved and runs nothing.
	BuildRunInput() (RunInput, error)
	SetResult(res RunResult) // Copies the run's result into the request.
	// Saves a change and restarts the four-hour expiry.
	SaveChange() error
	// Saves the request, with each change made through SharedFields, and
	// its Updated time as given.
	writeFile() error
}

func (rec *Record) SharedFields() *Shared { return &rec.Shared }

func (rec *Record) BuildCard() Card { return BuildPRCard(*rec) }

func (rec *Record) Tool() string { return GitHubTool }

func (rec *Record) RunnerName() string { return "pde-gh" }

// Keeps only Exit and Output, since a Record has no other result field.
func (rec *Record) SetResult(res RunResult) { rec.Exit, rec.Output = res.Exit, res.Output }

func (rec *Record) SaveChange() error { return Save(*rec) }

func (rec *Record) writeFile() error { return Write(*rec) }
