package branchcheck

import (
	"errors"
	"flag"
	"fmt"
	"io"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"

	"pdev/internal/toolcli"
)

const tool = "pde-check-branch"

const usage = `usage: pde-check-branch [--json] [-q] [--] BRANCH
Refuses a badly named new branch. A branch that already exists here or
on a remote always passes. A regex in git config --local
pde.branchPattern replaces the <type>/<words> rule.
  -h, --help   print this help
  --json       print one JSON object to stdout
  -q, --quiet  print nothing to stdout
example: pde-check-branch -- fix/abc-12-login-timeout
exit: 0 allowed, 1 refused, 2 wrong usage, 3 could not check
`

// names.toml's [branch] parse pattern holds the same types and words rule.
var (
	branchTypes = []string{
		"feat", "fix", "docs", "test", "refactor", "perf",
		"build", "ci", "chore", "style", "revert", "vibe",
	}
	defaultRule = regexp.MustCompile(
		`^(` + strings.Join(branchTypes, "|") + `)/[a-z0-9]+(-[a-z0-9]+)*$`,
	)
)

const maxWords = 48

type checkResult struct {
	Branch  string `json:"branch"`
	Allowed bool   `json:"allowed"`
	// "exists" for a branch that is already here or on a remote, "pattern"
	// under pde.branchPattern, and "default" under the <type>/<words> rule.
	Rule string `json:"rule"`
	// pde.branchPattern, or null when the rule is not "pattern".
	Pattern *string `json:"pattern"`

	refusal []string
}

// Checks the branch that args name against the rules of the git repository
// at dir, and returns the exit code. args leave out the program name.
func RunCommand(args []string, dir string, stdout, stderr io.Writer) int {
	wantsJSON := toolcli.WantsJSON(args)
	branch, err := parseArgs(args)
	if errors.Is(err, flag.ErrHelp) {
		fmt.Fprint(stdout, usage)
		return toolcli.ExitOK
	}

	var result *checkResult
	var failure *toolcli.Failure
	if err != nil {
		failure = &toolcli.Failure{
			Code:         toolcli.CodeUsage,
			Message:      err.Error(),
			RecoveryHint: "run pde-check-branch --help for more",
		}
	} else {
		result, failure = checkBranch(dir, branch)
	}

	exit := toolcli.ExitOK
	switch {
	case failure != nil:
		exit = failure.ExitCode()
		toolcli.PrintFailure(stderr, tool, failure)
	case !result.Allowed:
		exit = toolcli.ExitNo
		toolcli.PrintError(stderr, tool, result.refusal...)
	}
	if wantsJSON {
		if err := toolcli.WriteReport(stdout, tool, exit, result, failure); err != nil {
			toolcli.PrintError(stderr, tool, err.Error())
		}
	}
	return exit
}

// Returns the one BRANCH argument. The -q flag only needs accepting, since
// this tool prints nothing to stdout but --help and --json.
func parseArgs(args []string) (string, error) {
	var asJSON, quiet bool
	flags := flag.NewFlagSet(tool, flag.ContinueOnError)
	flags.SetOutput(io.Discard)
	flags.BoolVar(&asJSON, "json", false, "")
	flags.BoolVar(&quiet, "q", false, "")
	flags.BoolVar(&quiet, "quiet", false, "")
	if err := flags.Parse(args); err != nil {
		return "", err
	}
	if asJSON && quiet {
		return "", errors.New("--json and -q cannot go together")
	}
	if flags.NArg() != 1 {
		return "", errors.New("give exactly one BRANCH")
	}
	return flags.Arg(0), nil
}

// An existing branch passes first, since it was named before this rule or
// by someone else. Then pde.branchPattern, when set, replaces the default
// rule.
func checkBranch(dir, branch string) (*checkResult, *toolcli.Failure) {
	gitDir, err := runGit(dir, "rev-parse", "--path-format=absolute", "--git-common-dir")
	if err != nil {
		return nil, &toolcli.Failure{
			Code:    toolcli.CodeCannotRun,
			Message: describeGitError(err),
		}
	}
	exists, err := hasBranch(dir, branch)
	if err != nil {
		return nil, wrapGitError(err)
	}
	if exists {
		return &checkResult{Branch: branch, Allowed: true, Rule: "exists"}, nil
	}

	pattern, ok, err := readBranchPattern(dir)
	if err != nil {
		return nil, wrapGitError(err)
	}
	if ok {
		// Go's own syntax, since POSIX mode rejects \w and \s, which bash's =~
		// accepted in the shell version.
		rule, err := regexp.Compile(pattern)
		if err != nil {
			return nil, &toolcli.Failure{
				Code: toolcli.CodeBadConfig,
				Message: fmt.Sprintf(
					"pde.branchPattern in %s is not a valid regex: %s",
					filepath.Join(gitDir, "config"),
					pattern,
				),
			}
		}
		result := &checkResult{
			Branch:  branch,
			Allowed: rule.MatchString(branch),
			Rule:    "pattern",
			Pattern: &pattern,
		}
		if !result.Allowed {
			result.refusal = []string{
				fmt.Sprintf("branch %s must match pde.branchPattern: %s", branch, pattern),
			}
		}
		return result, nil
	}

	_, words, _ := strings.Cut(branch, "/")
	result := &checkResult{
		Branch:  branch,
		Allowed: defaultRule.MatchString(branch) && len(words) <= maxWords,
		Rule:    "default",
	}
	if !result.Allowed {
		result.refusal = []string{
			fmt.Sprintf("branch %s must be <type>/<words>, such as fix/abc-12-login-timeout", branch),
			"type: " + strings.Join(branchTypes, ", "),
			fmt.Sprintf("words: lowercase letters and digits joined by single hyphens, at most %d characters", maxWords),
		}
	}
	return result, nil
}

func hasBranch(dir, branch string) (bool, error) {
	if hasRef(dir, "refs/heads/"+branch) {
		return true, nil
	}
	remotes, err := runGit(dir, "remote")
	if err != nil {
		return false, err
	}
	for _, remote := range strings.Fields(remotes) {
		if hasRef(dir, "refs/remotes/"+remote+"/"+branch) {
			return true, nil
		}
	}
	return false, nil
}

func hasRef(dir, ref string) bool {
	_, err := runGit(dir, "show-ref", "--verify", "--quiet", ref)
	return err == nil
}

// Returns pde.branchPattern from this repository's own config, never a
// global one, and whether it is set.
func readBranchPattern(dir string) (string, bool, error) {
	pattern, err := runGit(dir, "config", "--local", "--get", "pde.branchPattern")
	var exitErr *exec.ExitError
	if errors.As(err, &exitErr) && exitErr.ExitCode() == 1 {
		return "", false, nil
	}
	if err != nil {
		return "", false, err
	}
	return pattern, true, nil
}

// Returns stdout without the final newline.
func runGit(dir string, args ...string) (string, error) {
	command := exec.Command("git", args...)
	command.Dir = dir
	output, err := command.Output()
	return strings.TrimSuffix(string(output), "\n"), err
}

func wrapGitError(err error) *toolcli.Failure {
	return &toolcli.Failure{
		Code:    toolcli.CodeCannotRun,
		Message: "git failed: " + describeGitError(err),
	}
}

// Returns git's own first stderr line when it printed one, since "exit
// status 128" alone says nothing.
func describeGitError(err error) string {
	var exitErr *exec.ExitError
	if errors.As(err, &exitErr) {
		if line, _, _ := strings.Cut(strings.TrimSpace(string(exitErr.Stderr)), "\n"); line != "" {
			return line
		}
	}
	return err.Error()
}
