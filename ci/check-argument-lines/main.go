// Package main reports each Go call or signature of 4 or more arguments
// in which two arguments share a line. Start reading at run.
package main

import (
	"cmp"
	"flag"
	"fmt"
	"go/ast"
	"go/parser"
	"go/token"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
)

// A list with fewer arguments may share lines.
const minArguments = 4

const (
	exitClean    = 0
	exitFindings = 1
	exitError    = 2
)

// One long argument list in which two arguments share a line.
type finding struct {
	// Where the list's opening parenthesis sits.
	position token.Position
	// Either "call" or "signature".
	kind  string
	count int
}

func (f finding) String() string {
	return fmt.Sprintf(
		"%s:%d:%d: %s has %d arguments and two share a line; put each on its own line, with a trailing comma",
		f.position.Filename,
		f.position.Line,
		f.position.Column,
		f.kind,
		f.count,
	)
}

// Where one argument starts and where it ends.
type span struct {
	start token.Pos
	end   token.Pos
}

func main() {
	os.Exit(run(os.Args[1:], os.Stdout, os.Stderr))
}

// Prints one line per finding and returns the exit code. With -warn it
// prints only how many findings there are, and they do not fail the run.
func run(args []string, stdout io.Writer, stderr io.Writer) int {
	flags := flag.NewFlagSet("check-argument-lines", flag.ContinueOnError)
	flags.SetOutput(stderr)
	warnOnly := flags.Bool("warn", false, "print only the number of findings, and exit 0")
	flags.Usage = func() {
		fmt.Fprintln(stderr, "usage: check-argument-lines [-warn] DIR...")
		flags.PrintDefaults()
	}
	if err := flags.Parse(args); err != nil {
		return exitError
	}
	if flags.NArg() == 0 {
		flags.Usage()
		return exitError
	}

	var findings []finding
	for _, root := range flags.Args() {
		found, err := findListsUnder(root)
		if err != nil {
			fmt.Fprintln(stderr, "check-argument-lines:", err)
			return exitError
		}
		findings = append(findings, found...)
	}

	if len(findings) == 0 {
		return exitClean
	}
	if *warnOnly {
		fmt.Fprintf(
			stdout,
			"warning: calls or signatures of %d or more arguments in which two share a line: %d; run the same command without -warn to list them\n",
			minArguments,
			len(findings),
		)
		return exitClean
	}
	for _, found := range findings {
		fmt.Fprintln(stdout, found)
	}
	return exitFindings
}

// Reads every .go file under root, test files included.
func findListsUnder(root string) ([]finding, error) {
	fileSet := token.NewFileSet()
	var findings []finding
	err := filepath.WalkDir(root, func(path string, entry fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		isGoFile := !entry.IsDir() && strings.HasSuffix(path, ".go")
		if !isGoFile {
			return nil
		}
		file, err := parser.ParseFile(
			fileSet,
			path,
			nil,
			parser.SkipObjectResolution,
		)
		if err != nil {
			return err
		}
		findings = append(findings, findSharedLineLists(fileSet, file)...)
		return nil
	})
	return findings, err
}

// A list is reported once, at its opening parenthesis, when one of its
// arguments starts on the line where the argument before it ends.
func findSharedLineLists(fileSet *token.FileSet, file *ast.File) []finding {
	var findings []finding
	ast.Inspect(file, func(node ast.Node) bool {
		var kind string
		var opening token.Pos
		var arguments []span
		switch node := node.(type) {
		case *ast.CallExpr:
			kind, opening = "call", node.Lparen
			arguments = listCallArguments(node)
		case *ast.FuncType:
			kind, opening = "signature", node.Params.Opening
			arguments = listParameters(node.Params)
		default:
			return true
		}

		isLong := len(arguments) >= minArguments
		sharesLine := hasSharedLine(fileSet, arguments)
		if isLong && sharesLine {
			findings = append(findings, finding{
				position: fileSet.Position(opening),
				kind:     kind,
				count:    len(arguments),
			})
		}
		return true
	})
	// A chained call is visited last link first, so put the findings in file order.
	slices.SortFunc(findings, func(a finding, b finding) int {
		return cmp.Compare(a.position.Offset, b.position.Offset)
	})
	return findings
}

func listCallArguments(call *ast.CallExpr) []span {
	var arguments []span
	for _, argument := range call.Args {
		arguments = append(arguments, span{
			start: argument.Pos(),
			end:   argument.End(),
		})
	}
	return arguments
}

// Lists each name as one parameter, so "a, b int" is two. A parameter
// with no name is one, and the last name of a group ends after its type.
func listParameters(parameters *ast.FieldList) []span {
	var arguments []span
	for _, field := range parameters.List {
		if len(field.Names) == 0 {
			arguments = append(arguments, span{
				start: field.Pos(),
				end:   field.End(),
			})
			continue
		}
		for _, name := range field.Names {
			arguments = append(arguments, span{
				start: name.Pos(),
				end:   name.End(),
			})
		}
		arguments[len(arguments)-1].end = field.End()
	}
	return arguments
}

// An argument that spans several lines shares only its last line with
// the argument after it.
func hasSharedLine(fileSet *token.FileSet, arguments []span) bool {
	for i := 1; i < len(arguments); i++ {
		previousEndLine := fileSet.Position(arguments[i-1].end).Line
		startLine := fileSet.Position(arguments[i].start).Line
		if startLine == previousEndLine {
			return true
		}
	}
	return false
}
