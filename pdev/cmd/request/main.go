// Package main is the request program, which asks the user before an agent
// changes a tool other than GitHub, and runs the change once approved.
package main

import (
	"os"

	"pdev/internal/requesttool"
)

func main() {
	os.Exit(requesttool.RunCommand(os.Args))
}
