// Package main reports each Go list of 4 or more items inside brackets
// in which two items share a line. Start reading at run.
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

// A list with fewer items may share lines.
const minItems = 4

const (
	exitClean    = 0
	exitFindings = 1
	exitError    = 2
)

// One long list in which two items share a line.
type finding struct {
	// Where the list's opening bracket sits.
	position token.Position
	// The kind of list, such as "argument list".
	kind  string
	count int
}

func (f finding) String() string {
	return fmt.Sprintf(
		"%s:%d:%d: %s has %d items and two share a line; put each on its own line, with a trailing comma",
		f.position.Filename,
		f.position.Line,
		f.position.Column,
		f.kind,
		f.count,
	)
}

// Where one item starts and where it ends.
type span struct {
	start token.Pos
	end   token.Pos
}

// One comma-separated list inside brackets.
type list struct {
	kind    string
	opening token.Pos
	items   []span
}

func main() {
	os.Exit(run(os.Args[1:], os.Stdout, os.Stderr))
}

// Prints one line per finding and returns the exit code. With -warn it
// prints only how many findings there are, and they do not fail the run.
func run(args []string, stdout io.Writer, stderr io.Writer) int {
	flags := flag.NewFlagSet("lintlists", flag.ContinueOnError)
	flags.SetOutput(stderr)
	warnOnly := flags.Bool("warn", false, "print only the number of findings, and exit 0")
	flags.Usage = func() {
		fmt.Fprintln(stderr, "usage: lintlists [-warn] DIR...")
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
			fmt.Fprintln(stderr, "lintlists:", err)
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
			"warning: lists of %d or more items inside brackets in which two share a line: %d; run the same command without -warn to list them\n",
			minItems,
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

// A list is reported once, at its opening bracket, when one of its
// items starts on the line where the item before it ends.
func findSharedLineLists(fileSet *token.FileSet, file *ast.File) []finding {
	var findings []finding
	ast.Inspect(file, func(node ast.Node) bool {
		for _, candidate := range collectLists(node) {
			isLong := len(candidate.items) >= minItems
			sharesLine := hasSharedLine(fileSet, candidate.items)
			if isLong && sharesLine {
				findings = append(findings, finding{
					position: fileSet.Position(candidate.opening),
					kind:     candidate.kind,
					count:    len(candidate.items),
				})
			}
		}
		return true
	})
	// A chained call is visited last link first, so put the findings in file order.
	slices.SortFunc(findings, func(a finding, b finding) int {
		return cmp.Compare(a.position.Offset, b.position.Offset)
	})
	return findings
}

// Returns the lists that node itself holds, and none for the lists of
// the nodes inside it. A list with no brackets, such as the values of a
// return, is never collected.
func collectLists(node ast.Node) []list {
	switch node := node.(type) {
	case *ast.CallExpr:
		return []list{{
			kind:    "argument list",
			opening: node.Lparen,
			items:   locateExpressions(node.Args),
		}}
	case *ast.CompositeLit:
		return []list{{
			kind:    "composite literal",
			opening: node.Lbrace,
			items:   locateExpressions(node.Elts),
		}}
	case *ast.IndexListExpr:
		return []list{{
			kind:    "type argument list",
			opening: node.Lbrack,
			items:   locateExpressions(node.Indices),
		}}
	case *ast.TypeSpec:
		return []list{
			makeFieldList("type parameter list", node.TypeParams),
		}
	case *ast.FuncType:
		return []list{
			makeFieldList("type parameter list", node.TypeParams),
			makeFieldList("parameter list", node.Params),
			makeFieldList("result list", node.Results),
		}
	}
	return nil
}

func locateExpressions(expressions []ast.Expr) []span {
	var items []span
	for _, expression := range expressions {
		items = append(items, span{
			start: expression.Pos(),
			end:   expression.End(),
		})
	}
	return items
}

// Counts each name as one item, so "a, b int" is two. A field with no
// name is one item, and the last name of a group ends after its type.
func makeFieldList(kind string, fields *ast.FieldList) list {
	// A signature with no results or no type parameters has no such list.
	if fields == nil {
		return list{kind: kind}
	}
	var items []span
	for _, field := range fields.List {
		if len(field.Names) == 0 {
			items = append(items, span{
				start: field.Pos(),
				end:   field.End(),
			})
			continue
		}
		for _, name := range field.Names {
			items = append(items, span{
				start: name.Pos(),
				end:   name.End(),
			})
		}
		items[len(items)-1].end = field.End()
	}
	return list{
		kind:    kind,
		opening: fields.Opening,
		items:   items,
	}
}

// An item that spans several lines shares only its last line with the
// item after it.
func hasSharedLine(fileSet *token.FileSet, items []span) bool {
	for i := 1; i < len(items); i++ {
		previousEndLine := fileSet.Position(items[i-1].end).Line
		startLine := fileSet.Position(items[i].start).Line
		if startLine == previousEndLine {
			return true
		}
	}
	return false
}
