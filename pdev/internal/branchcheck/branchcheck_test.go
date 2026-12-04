package branchcheck

import (
	"bytes"
	"os/exec"
	"strings"
	"testing"
)

// Worktrunk blocks wt switch on any exit but 0, and agents read the code to
// tell a refused name (1) from wrong usage (2) or a broken setup (3). An
// existing branch must pass, so people can still check out others' branches.
func TestRunCommandExitFollowsBranchRules(t *testing.T) {
	tests := map[string]struct {
		pattern     string
		existing    string
		outsideRepo bool
		args        []string
		wantExit    int
	}{
		"type and words": {
			args:     []string{"fix/abc-12-login-timeout"},
			wantExit: 0,
		},
		"unknown type": {
			args:     []string{"bugfix/login-timeout"},
			wantExit: 1,
		},
		"words of 48 characters": {
			args:     []string{"fix/" + strings.Repeat("a", 48)},
			wantExit: 0,
		},
		"words of 49 characters": {
			args:     []string{"fix/" + strings.Repeat("a", 49)},
			wantExit: 1,
		},
		"old local branch": {
			existing: "refs/heads/bugfix/old/task",
			args:     []string{"bugfix/old/task"},
			wantExit: 0,
		},
		"branch only on a remote": {
			existing: "refs/remotes/github/patch_1",
			args:     []string{"patch_1"},
			wantExit: 0,
		},
		"repository pattern": {
			pattern:  "^[A-Z]+-[0-9]+-[a-z0-9-]+$",
			args:     []string{"ABC-14-task"},
			wantExit: 0,
		},
		"pattern replaces the default": {
			pattern:  "^[A-Z]+-[0-9]+-[a-z0-9-]+$",
			args:     []string{"fix/login-timeout"},
			wantExit: 1,
		},
		"broken pattern": {
			pattern:  "^(fix",
			args:     []string{"fix/login-timeout"},
			wantExit: 3,
		},
		"outside a repository": {
			outsideRepo: true,
			args:        []string{"fix/login-timeout"},
			wantExit:    3,
		},
		"no branch": {
			args:     []string{},
			wantExit: 2,
		},
	}
	for name, test := range tests {
		t.Run(name, func(t *testing.T) {
			dir := t.TempDir()
			if !test.outsideRepo {
				dir = makeRepo(t)
			}
			if test.existing != "" {
				mustRunGit(t, dir, "update-ref", test.existing, "HEAD")
			}
			if test.pattern != "" {
				mustRunGit(t, dir, "config", "pde.branchPattern", test.pattern)
			}

			exit, _, stderr := runCommand(t, dir, test.args...)

			if exit != test.wantExit {
				t.Errorf("pde-check-branch %q exit = %d, want %d\n%s", test.args, exit, test.wantExit, stderr)
			}
		})
	}
}

// Scripts parse stdout with --json on every exit, including a usage error
// that comes before the --json flag, so the object's shape must not drift.
func TestRunCommandPrintsOneJSONObject(t *testing.T) {
	tests := map[string]struct {
		args     []string
		wantJSON string
	}{
		"refused branch": {
			args:     []string{"--json", "Feat/x"},
			wantJSON: `{"tool":"pde-check-branch","exit":1,"ok":false,"result":{"branch":"Feat/x","allowed":false,"rule":"default","pattern":null},"error":null}`,
		},
		"unknown flag before --json": {
			args:     []string{"--bogus", "--json", "fix/x"},
			wantJSON: `{"tool":"pde-check-branch","exit":2,"ok":false,"result":null,"error":{"code":"usage","message":"flag provided but not defined: -bogus","recovery_hint":"run pde-check-branch --help for more"}}`,
		},
	}
	for name, test := range tests {
		t.Run(name, func(t *testing.T) {
			dir := makeRepo(t)

			_, stdout, _ := runCommand(t, dir, test.args...)

			if stdout != test.wantJSON+"\n" {
				t.Errorf("stdout = %s\nwant     %s", stdout, test.wantJSON)
			}
		})
	}
}

// Worktrunk shows stderr when it refuses a switch, so a refusal must say
// which rule the branch broke, under the tool's name.
func TestRunCommandExplainsRefusalOnStderr(t *testing.T) {
	dir := makeRepo(t)

	_, _, stderr := runCommand(t, dir, "Feat/x")

	want := "pde-check-branch: branch Feat/x must be <type>/<words>"
	if !strings.HasPrefix(stderr, want) {
		t.Errorf("stderr = %q, want it to start with %q", stderr, want)
	}
}

// An agent that asks for help must not read it as a failure, as it did when
// the shell version checked a branch named --help.
func TestRunCommandHelpPassesWithUsage(t *testing.T) {
	exit, stdout, _ := runCommand(t, t.TempDir(), "--help")

	if exit != 0 || !strings.HasPrefix(stdout, "usage: pde-check-branch") {
		t.Errorf("--help exit = %d, stdout = %q; want 0 and the usage", exit, stdout)
	}
}

// Runs RunCommand in dir and returns its exit code, stdout and stderr.
func runCommand(t *testing.T, dir string, args ...string) (int, string, string) {
	t.Helper()
	var stdout, stderr bytes.Buffer
	exit := RunCommand(args, dir, &stdout, &stderr)
	return exit, stdout.String(), stderr.String()
}

// Makes a repository with one commit and a remote named github, as a
// clone has, and keeps the user's own git config out of every test.
func makeRepo(t *testing.T) string {
	t.Helper()
	t.Setenv("GIT_CONFIG_GLOBAL", "/dev/null")
	t.Setenv("GIT_CONFIG_NOSYSTEM", "1")
	dir := t.TempDir()
	mustRunGit(t, dir, "init", "--quiet")
	mustRunGit(t, dir, "remote", "add", "github", "https://example.invalid/repo.git")
	mustRunGit(
		t,
		dir,
		"-c", "user.name=Test",
		"-c", "user.email=test@example.invalid",
		"commit", "--quiet", "--allow-empty", "-m", "seed",
	)
	return dir
}

// Runs git in dir and stops the test when it fails.
func mustRunGit(t *testing.T, dir string, args ...string) {
	t.Helper()
	command := exec.Command("git", args...)
	command.Dir = dir
	if output, err := command.CombinedOutput(); err != nil {
		t.Fatalf("git %s: %v\n%s", strings.Join(args, " "), err, output)
	}
}
