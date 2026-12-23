# check-argument-lines

Reports each Go call or signature of 4 or more arguments in which two
arguments share a line. The Go style of this repository puts each
argument of such a list on its own line, with a trailing comma:

```go
total := add(
	first,
	second,
	third,
	fourth,
)
```

A list is reported when one of its arguments starts on the line where
the argument before it ends. So a list wrapped over several lines is
reported too, and so is a list kept on one line between parentheses
that sit on lines of their own. The check does not look at where the
parentheses sit. Names that share a type, as in `a, b int`, count as
two arguments. A signature is the parameter list of a function
declaration, a function literal or a function type. Result lists are
not checked. Test files count too.

## Run it

```bash
cd ci/check-argument-lines
go run . ../../prs
```

Each finding is one line with the file, the line and column of the
list's opening parenthesis, and the fix:

```text
../../prs/main/main.go:12:9: call has 5 arguments and two share a line; put each on its own line, with a trailing comma
```

The program exits 0 for no finding, 1 for some and 2 for an error,
such as a file that does not parse. `go run` prints a code other than
0 as `exit status N`, and itself exits 1.

## In make check

`make check` in `planner`, `kanban` and `prs` runs the tool on the
module. `planner` and `kanban` still have such lists, so their
`Makefile` passes `-warn`. With `-warn` the tool prints only the
number of findings, as a warning, and exits 0. To make a module fail on a finding,
remove `-warn` from its `Makefile`.

## Checks

```bash
make check
```
