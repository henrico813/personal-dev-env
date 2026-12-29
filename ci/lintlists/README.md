# lintlists

Reports each Go list of 4 or more items inside brackets in which two
items share a line. The Go style of this repository puts each item of
such a list on its own line, with a trailing comma:

```go
total := add(
	first,
	second,
	third,
	fourth,
)
```

## Which lists

These lists are checked:

- the arguments of a call
- the parameters and the results of a signature, which is that of a
  function declaration, a function literal, a function type or an
  interface method
- type parameters and type arguments
- the elements of a slice, array, map or struct literal, which
  includes each row of a test table

A list is reported when one of its items starts on the line where the
item before it ends. So a list wrapped over several lines is reported
too, and so is a list kept on one line between brackets that sit on
lines of their own. A table of numbers, such as a byte table or a
matrix row of 4 or more values, is reported like any other literal.
Names that share a type, as in `a, b int`, count as two items. Test
files count too, and so does each `.go` file in a `testdata` or
`vendor` folder, which `go build ./...` skips.

Lists with no brackets of their own are not checked: the values of a
`return`, the sides of an assignment, the values of a `case`, the
names of a `var` or `const`, and the names of one struct field group,
such as `a, b, c, d int`.

The check does not look at where the brackets sit, so it does not
check for the trailing comma either. Go itself requires that comma once
the closing bracket has a line of its own.

## Run it

```bash
cd ci/lintlists
go run . ../../prs
```

Each finding is one line with the file, the line and column of the
list's opening bracket, the kind of list, and the fix:

```text
../../prs/main/main.go:12:9: argument list has 5 items and two share a line; put each on its own line, with a trailing comma
```

The kinds are `argument list`, `parameter list`, `result list`,
`type parameter list`, `type argument list` and `composite literal`.

The program exits 0 for no finding, 1 for some and 2 for an error,
such as a file that does not parse. `go run` prints a code other than
0 as `exit status N`, and itself exits 1.

Give the tool a real folder. It reads nothing under a folder argument
that is a symlink, and exits 0.

## In make check

`make check` in `planner`, `kanban` and `prs` runs the tool on the
module. A module that still has such lists passes `-warn` in its
`Makefile`. With `-warn` the tool prints only the number of findings,
as a warning, and exits 0. To make a module fail on a finding, remove
`-warn` from its `Makefile`.

## Checks

```bash
make check
```
