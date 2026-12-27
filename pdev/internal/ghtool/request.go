package ghtool

import (
	"fmt"
	"io"
	"os"
	"slices"
	"strconv"
	"strings"
)

// One gh pr command as Parse read it. The approval text, the card and the
// saved payload are all made from it.
type Request struct {
	Operation string
	Title     string
	Body      string
	// From --repo, or else the folder's repository as prepareRequest looked
	// it up. The card shows it, and the run names it to gh.
	Repo string
	// The PR number or branch the command names. pde-gh-write replaces a
	// branch or a gap with the number before it files the command.
	Target   string
	Base     string // From --base. pr create needs it to name a branch with an open PR.
	Command  string // Quoted command shown to the approver.
	Args     []string
	HasTitle bool
	HasBody  bool
	BodyFile bool // Body is sent to gh on standard input.
	// prepareRequest fills both in from its message.
	ID        string
	Directory string
}

var valueFlags = map[string]string{
	"--title": "title", "-t": "title", "--subject": "title",
	"--body": "body", "-b": "body",
	"--body-file": "file", "-F": "file",
	"--repo": "repo", "-R": "repo",
}

// gh pr close and reopen post --comment as a PR comment, so the approver must
// see it as the body. For pr review, -c is a switch.
var commentIsBody = map[string]bool{"close": true, "reopen": true}

var writeOperations = []string{"create", "edit", "comment", "review", "merge", "ready", "close", "reopen"}

// Returns the gh pr commands pde-gh-write accepts.
func ListWriteOperations() []string { return slices.Clone(writeOperations) }

// Body files are read once and sent to gh on standard input, so gh posts the
// approved text.
func Parse(args []string, stdin io.Reader) (Request, error) {
	return parseWithBody(args, func(path string) ([]byte, error) {
		if path == "-" {
			return io.ReadAll(stdin)
		}
		return os.ReadFile(path)
	})
}

// Reads args as Parse does, and gets the text of each body file from
// readBody, which is given the path as the command names it.
func parseWithBody(args []string, readBody func(path string) ([]byte, error)) (Request, error) {
	if len(args) < 2 || args[0] != "pr" {
		return Request{}, fmt.Errorf("usage: pde-gh-write [--retry] pr {%s} [gh arguments...]", strings.Join(writeOperations, "|"))
	}
	req := Request{Operation: args[1], Args: append([]string(nil), args...)}
	if !slices.Contains(writeOperations, req.Operation) {
		return Request{}, fmt.Errorf("refuses gh pr %s; it accepts only pr %s; run other gh pr commands with gh", req.Operation, strings.Join(writeOperations, ", "))
	}
	// gh gives an option that takes a value the next argument, even one
	// starting with -, so an unlisted option may have taken it as its value.
	afterUnlisted := false
	for index := 2; index < len(args); index++ {
		arg := args[index]
		switch {
		case arg == "--":
			return Request{}, fmt.Errorf("refuses arguments after --")
		case !strings.HasPrefix(arg, "-") || arg == "-":
			afterUnlisted = false
			continue
		case afterUnlisted:
			option := args[index-1]
			fix := "move " + option + " to the end"
			// A short -x=v is refused below, so only a long option can take =.
			if strings.HasPrefix(option, "--") {
				fix += ", or give its value with ="
			}
			return Request{}, fmt.Errorf("cannot tell whether %s is the value of %s, an option this program does not know; %s", arg, option, fix)
		case len(arg) > 2 && arg[1] != '-':
			// gh reads -bTEXT as -b TEXT and -db=x as -d -b x; refusing
			// them is simpler than reading them the same way.
			return Request{}, fmt.Errorf("refuses joined short option %s; give each option on its own, with a space before its value, such as -b TEXT", arg)
		}
		name, value, inline := strings.Cut(arg, "=")
		if name == "--web" || name == "-w" {
			return Request{}, fmt.Errorf("refuses browser-based PR writes")
		}
		kind, ok := valueFlags[name]
		if commentIsBody[req.Operation] && (name == "--comment" || name == "-c") {
			kind, ok = "body", true
		}
		takesValue, listed := targetFlags[req.Operation][name]
		if ok {
			takesValue, listed = true, true
		}
		if !listed {
			afterUnlisted = !inline
			continue
		}
		if !takesValue {
			continue
		}
		if !inline {
			index++
			if index == len(args) {
				return Request{}, fmt.Errorf("%s requires a value", name)
			}
			value = args[index]
		}
		if name == "--base" || name == "-B" {
			req.Base = value
		}
		switch kind {
		case "title":
			req.Title, req.HasTitle = value, true
		case "body":
			req.Body, req.HasBody = value, true
		case "repo":
			req.Repo = value
		case "file":
			body, err := readBody(value)
			if err != nil {
				return Request{}, fmt.Errorf("read PR body file: %w", err)
			}
			req.Body, req.HasBody, req.BodyFile = string(body), true, true
			if inline {
				req.Args[index] = "--body-file=-"
			} else {
				req.Args[index-1], req.Args[index] = "--body-file", "-"
			}
		}
	}
	target, unknown := findTarget(req.Operation, args[2:])
	if err := checkTarget(req.Operation, target, unknown); err != nil {
		return Request{}, err
	}
	req.Target = target
	req.Command = commandText(args)
	return req, nil
}

// Refuses a target the approval could not name as one pull request of the
// repository shown. gh takes the repository from a URL, even with --repo, and
// an option missing from targetFlags may have taken the number as its value.
func checkTarget(operation, target string, unknown bool) error {
	actsOnExistingPR := operation != "create"
	hasArgument := target != ""
	switch {
	case isURL(target):
		return fmt.Errorf("refuses the URL %s as the pull request, because gh would take the repository from it; give the number and --repo OWNER/REPO instead", target)
	case hasArgument && !actsOnExistingPR:
		return fmt.Errorf("refuses the argument %s, because gh pr create takes options only; leave it out, or give it as the value of an option", target)
	case unknown && actsOnExistingPR:
		return fmt.Errorf("cannot tell which argument is the pull request, because an option this program does not know comes before it; give the number right after pr %s", operation)
	}
	return nil
}

// Reports whether target is a URL, such as a pull request's web address.
func isURL(target string) bool {
	return strings.Contains(target, "://")
}

// Reports whether target is a pull request number, as gh reads one.
func isPRNumber(target string) bool {
	number, err := strconv.Atoi(target)
	return err == nil && number > 0 && strconv.Itoa(number) == target
}

// Lists, per operation, the options from gh pr OPERATION --help that may come
// before the PR number, with true for one whose value Parse and findTarget
// skip, so in "gh pr edit --base main 12" the PR is 12 and not main. When gh
// adds an option, add it here, or a command with it before the number is
// refused.
var targetFlags = map[string]map[string]bool{
	// A create has no PR number, so its options are listed for Parse only.
	"create": {
		"--assignee": true, "-a": true, "--attach": true, "--base": true, "-B": true,
		"--head": true, "-H": true, "--label": true, "-l": true, "--milestone": true, "-m": true,
		"--project": true, "-p": true, "--recover": true, "--reviewer": true, "-r": true,
		"--template": true, "-T": true,
		"--draft": false, "-d": false, "--dry-run": false, "--editor": false, "-e": false,
		"--fill": false, "-f": false, "--fill-first": false, "--fill-verbose": false,
		"--no-maintainer-edit": false,
	},
	"edit": {
		"--add-assignee": true, "--add-label": true, "--add-project": true, "--add-reviewer": true,
		"--remove-assignee": true, "--remove-label": true, "--remove-project": true, "--remove-reviewer": true,
		"--attach": true, "--base": true, "-B": true, "--milestone": true, "-m": true,
		"--remove-milestone": false,
	},
	// -m takes a milestone for edit and no value for merge.
	"merge": {
		"--admin": false, "--auto": false, "--delete-branch": false, "-d": false, "--disable-auto": false,
		"--merge": false, "-m": false, "--rebase": false, "-r": false, "--squash": false, "-s": false,
		"--author-email": true, "-A": true, "--match-head-commit": true,
	},
	"close":  {"--comment": true, "-c": true, "--delete-branch": false, "-d": false},
	"reopen": {"--comment": true, "-c": true},
	"review": {"--approve": false, "-a": false, "--comment": false, "-c": false, "--request-changes": false, "-r": false},
	"comment": {
		"--attach": true, "--create-if-none": false, "--delete-last": false, "--edit-last": false,
		"--editor": false, "-e": false, "--yes": false,
	},
	"ready": {"--undo": false},
}

// Returns the first argument that is neither an option nor an option's value.
// An option missing from the lists may take the next argument as its value, so
// meeting one first reports unknown instead of guessing.
func findTarget(operation string, args []string) (target string, unknown bool) {
	index, unknown := findTargetIndex(operation, args)
	if index < 0 {
		return "", unknown
	}
	return args[index], false
}

// Returns where the target that findTarget returns is in args, or -1 when
// args name none.
func findTargetIndex(operation string, args []string) (index int, unknown bool) {
	for index := 0; index < len(args); index++ {
		name, _, inline := strings.Cut(args[index], "=")
		takesValue, known := targetFlags[operation][name]
		if _, ok := valueFlags[name]; ok {
			takesValue, known = true, true
		}
		switch {
		case !strings.HasPrefix(name, "-"):
			return index, false
		case !known:
			return -1, true
		case takesValue && !inline:
			index++
		}
	}
	return -1, false
}

// Returns the PR number or branch that Parse found in a saved command.
func FindCommandTarget(args []string) (target string, unknown bool) {
	return findTarget(args[1], args[2:])
}

// Returns args with the pull request number as the target, in place of the
// branch the command named, or right after the subcommand when it named none.
func replaceTarget(args []string, number string) []string {
	pinned := []string{args[0], args[1], number}
	named, _ := findTargetIndex(args[1], args[2:])
	for index, arg := range args[2:] {
		if index != named {
			pinned = append(pinned, arg)
		}
	}
	return pinned
}

// Returns the options of a saved command that change what gh does, each with
// its value, in the order given. It leaves out the pull request, the
// repository, the title and the body, which the card shows on other lines.
func listShownOptions(args []string) []string {
	operation, rest := args[1], args[2:]
	target, _ := findTargetIndex(operation, rest)
	if operation == "create" {
		// A create names no pull request, so every argument is shown.
		target = -1
	}
	var shown []string
	for index := 0; index < len(rest); index++ {
		arg := rest[index]
		name, _, inline := strings.Cut(arg, "=")
		isOption := strings.HasPrefix(arg, "-")
		takesNextValue := targetFlags[operation][name] && !inline
		hasNext := index+1 < len(rest)
		switch {
		case index == target:
			continue
		case !isOption:
			shown = append(shown, arg)
		case isShownElsewhere(operation, name):
			if !inline {
				index++
			}
		case takesNextValue && hasNext:
			shown = append(shown, arg, rest[index+1])
			index++
		default:
			shown = append(shown, arg)
		}
	}
	return shown
}

// Reports whether the card shows the value of option name on its own line,
// as the repository, the title or the body.
func isShownElsewhere(operation, name string) bool {
	_, isValueFlag := valueFlags[name]
	postsComment := commentIsBody[operation]
	isCommentOption := name == "--comment" || name == "-c"
	return isValueFlag || (postsComment && isCommentOption)
}

func commandText(args []string) string {
	quoted := make([]string, len(args))
	for index, arg := range args {
		quoted[index] = strconv.Quote(arg)
	}
	return "gh " + strings.Join(quoted, " ")
}
