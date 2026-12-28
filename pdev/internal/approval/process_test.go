package approval

import (
	"os"
	"slices"
	"testing"
)

// A request saved without a runner has PID 0, which ProcessAlive calls alive,
// so it must still get one or a late approval never runs. A live runner is
// kept, so a rerun starts no second runner.
func TestEnsureRunnerRestartsOnlyAbsentRunners(t *testing.T) {
	var started []int
	start := func(rec *Record) { started = append(started, rec.RunnerPID) }

	EnsureRunner(&Record{ID: "none", RunnerPID: 0}, start)
	EnsureRunner(&Record{ID: "live", RunnerPID: os.Getpid()}, start)

	if !slices.Equal(started, []int{0}) {
		t.Errorf("runners started for PIDs %v, want only for PID 0", started)
	}
}

// The user cannot answer a phone notice. Only a card that asks on the phone
// may start a phone question, or a tap could approve what the tool wanted
// read on a full screen.
func TestStartWaitingProgramsHonorsCardPhone(t *testing.T) {
	cases := []struct {
		phone        string
		wantQuestion bool
	}{
		{
			phone:        PhoneAsk,
			wantQuestion: true,
		},
		{
			phone:        PhoneNotice,
			wantQuestion: false,
		},
		{
			phone:        PhoneNone,
			wantQuestion: false,
		},
	}
	for _, tc := range cases {
		t.Run(tc.phone, func(t *testing.T) {
			t.Setenv("XDG_STATE_HOME", t.TempDir())
			t.Setenv("HERDR_ENV", "")
			rec := &Record{Version: RecordVersion, ID: makeTestID("req1"), State: StatePending, Card: Card{Phone: tc.phone}}
			if err := rec.SaveChange(); err != nil {
				t.Fatal(err)
			}

			start, err := StartWaitingPrograms(makeTestID("req1"), "/bin/true", func(*Record) {})

			if err != nil {
				t.Fatal(err)
			}
			saved, err := LoadRecord(makeTestID("req1"))
			if err != nil {
				t.Fatal(err)
			}
			startedQuestion := saved.MoshiPID != 0
			isNew := start == WaitingNew
			gotWantedQuestion := startedQuestion == tc.wantQuestion
			if !isNew || !gotWantedQuestion {
				t.Errorf("start %v with phone question %v, want a new request with question %v", start, startedQuestion, tc.wantQuestion)
			}
		})
	}
}
