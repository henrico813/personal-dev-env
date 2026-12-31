package app

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"prs/internal/cache"
	"prs/internal/github"
)

// The side pane prints the status strip when it has 3 rows or fewer, and
// the longer details otherwise. A wrong choice cuts the checks off a phone
// with its keyboard up, or wastes the rows of a taller side pane.
func TestPrintDetailsFitsSidePaneRows(t *testing.T) {
	tests := []struct {
		name      string
		lines     string
		wantTitle bool
	}{
		{
			name:      "3 rows",
			lines:     "3",
			wantTitle: false,
		},
		{
			name:      "4 rows",
			lines:     "4",
			wantTitle: true,
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			store := saveList(
				t,
				cache.List{
					PullRequests: []github.PullRequest{
						listedPR,
					},
				},
			)
			t.Setenv(
				"FZF_PREVIEW_LINES",
				tt.lines,
			)
			t.Setenv(
				"FZF_PREVIEW_COLUMNS",
				"50",
			)
			a := &prsApp{
				self:  "prs",
				now:   listedPR.UpdatedAt.Add(2 * time.Hour),
				store: store,
			}

			got := printDetailsFor(
				t,
				a,
				t.TempDir(),
				listedRow,
			)

			hasTitle := strings.Contains(
				got,
				listedPR.Title,
			)
			if !strings.HasPrefix(
				got,
				"#12 OPEN",
			) || hasTitle != tt.wantTitle {
				t.Errorf(
					"side pane shows the title %v, want %v:\n%s",
					hasTitle,
					tt.wantTitle,
					got,
				)
			}
		})
	}
}

// Waits in place of the PR list screen's fzf, after writing the path of
// its --listen socket to READY, and runs its r binding's command once the
// PRESS file exists.
const listeningFzf = `#!/bin/sh
for arg; do
  case "$arg" in
  --listen=*) echo "${arg#--listen=}" > "$READY.tmp" && mv "$READY.tmp" "$READY" ;;
  --bind=r:execute-silent\(*\)) r=${arg#--bind=r:execute-silent\(}; r=${r%\)} ;;
  esac
done
while [ ! -e "$PRESS" ]; do sleep 0.01; done
sh -c "$r"
exec sleep 30
`

// The PR list screen must refresh a saved list at start, and again on each
// press of r, whose binding sends prs a refresh request. Otherwise the list
// stays as old as the last run, and r does nothing.
func TestPickPullRequestRefreshesOnSignal(t *testing.T) {
	bin := writeScripts(
		t,
		map[string]string{
			"gh":  fakeGH,
			"fzf": listeningFzf,
		},
	)
	ready := filepath.Join(
		bin,
		"ready",
	)
	press := filepath.Join(
		bin,
		"press",
	)
	ghLog := filepath.Join(
		bin,
		"gh-log",
	)
	saveList(
		t,
		cache.List{
			FetchedAt: time.Now(),
			PullRequests: []github.PullRequest{
				listedPR,
			},
		},
	)
	// prs starts with the fake fzf as its PR list screen.
	startPRs(
		t,
		"READY="+ready,
		"PRESS="+press,
		"GH_ANSWER=works",
		"GH_LOG="+ghLog,
		"TMPDIR="+t.TempDir(),
		"PATH="+bin+":"+os.Getenv("PATH"),
	)
	// The fake fzf names the socket, so the test can stand in for fzf.
	waitForFile(
		t,
		ready,
	)
	socket, err := os.ReadFile(ready)
	if err != nil {
		t.Fatal(err)
	}
	listenAsFzf(
		t,
		filepath.Dir(strings.TrimSpace(string(socket))),
	)
	// The saved list refreshes at start, so a second list query can only
	// come from r.
	if !waitForLog(
		t,
		ghLog,
		"list",
		1,
	) {
		t.Fatal("prs did not refresh the saved list at start")
	}

	// The fake fzf runs the r binding's command, as a press of r does.
	writeFile(
		t,
		press,
		"",
		0o600,
	)
	refreshed := waitForLog(
		t,
		ghLog,
		"list",
		2,
	)

	if !refreshed {
		t.Error("r did not start a second list query")
	}
}

// A hub reads the saved list for failed checks while the screen is closed,
// so prs refresh must save what GitHub lists and say nothing.
func TestRefreshSavesListWithoutScreen(t *testing.T) {
	output := runPRs(
		t,
		"works",
		"refresh",
	)

	store, err := cache.Open()
	if err != nil {
		t.Fatal(err)
	}
	list, err := store.ReadList()
	if err != nil {
		t.Fatal(err)
	}
	if output != "" {
		t.Errorf(
			"prs refresh printed %q, want nothing",
			output,
		)
	}
	isListedPR := func() bool {
		hasOnePullRequest := len(list.PullRequests) == 1
		return hasOnePullRequest && list.PullRequests[0].Number == listedPR.Number
	}
	if !isListedPR() {
		t.Errorf(
			"saved list holds %v, want pull request %d",
			list.PullRequests,
			listedPR.Number,
		)
	}
	if time.Since(list.FetchedAt) > time.Minute {
		t.Errorf(
			"saved list is stamped %v, want now",
			list.FetchedAt,
		)
	}
}

// A failed fetch must not save an empty list with a new time, or a hub
// would take every failing check as fixed and report it again later.
// It must exit 1 with the reason, since the exit code raises the job's alert.
func TestRefreshFailsKeepingOldList(t *testing.T) {
	fetchedAt := time.Date(
		2026,
		10,
		31,
		9,
		0,
		0,
		0,
		time.UTC,
	)
	store := saveList(
		t,
		cache.List{
			FetchedAt:    fetchedAt,
			PullRequests: []github.PullRequest{listedPR},
		},
	)
	useGH(
		t,
		"fail",
	)

	code, output := runRefreshWithoutPause(store)

	list, err := store.ReadList()
	if err != nil {
		t.Fatal(err)
	}
	if code != 1 {
		t.Errorf(
			"prs refresh exited %d, want 1",
			code,
		)
	}
	if !strings.Contains(
		output,
		failedReason,
	) {
		t.Errorf(
			"prs refresh printed %q, want the reason %q",
			output,
			failedReason,
		)
	}
	isKept := list.FetchedAt.Equal(fetchedAt) && len(list.PullRequests) == 1
	if !isKept {
		t.Errorf(
			"saved list is %v, want the old one kept",
			list,
		)
	}
}

// One brief gh failure, as on a network drop, must not fail the timed job,
// since each failed run sends the user a phone alert.
func TestRefreshSavesListAfterFailedFetch(t *testing.T) {
	store := saveList(
		t,
		cache.List{},
	)
	useGH(
		t,
		"fail-once",
	)
	t.Setenv(
		"GH_FAILED",
		filepath.Join(
			t.TempDir(),
			"failed",
		),
	)

	code, output := runRefreshWithoutPause(store)

	list, err := store.ReadList()
	if err != nil {
		t.Fatal(err)
	}
	if code != 0 {
		t.Errorf(
			"prs refresh exited %d and printed %q, want 0",
			code,
			output,
		)
	}
	if len(list.PullRequests) != 1 {
		t.Errorf(
			"saved list holds %v, want pull request %d",
			list.PullRequests,
			listedPR.Number,
		)
	}
}

// Runs prs refresh on store with no pause before its retry, and returns
// its exit code and what it printed.
func runRefreshWithoutPause(store cache.Store) (
	int,
	string,
) {
	var output bytes.Buffer
	a := &prsApp{
		stdout: &output,
		stderr: &output,
		store:  store,
	}
	code := a.refreshSavedList(0)
	return code, output.String()
}
