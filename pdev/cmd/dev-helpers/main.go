// Package main is dev-helpers, one program for the pde tools that were shell
// scripts. The installer links each tool's name, such as pde-check-branch,
// to it, and the name it was started under picks the tool.
package main

import (
	"fmt"
	"os"
	"path/filepath"

	"pdev/internal/branchcheck"
	"pdev/internal/toolcli"
)

const toolList = "pde-check-branch"

func main() {
	switch filepath.Base(os.Args[0]) {
	case "pde-check-branch":
		os.Exit(branchcheck.RunCommand(os.Args[1:], ".", os.Stdout, os.Stderr))
	}
	// The installer checks a new build with dev-helpers --help.
	if len(os.Args) == 2 && (os.Args[1] == "--help" || os.Args[1] == "-h") {
		fmt.Printf("dev-helpers runs as one of its tools: %s\n", toolList)
		os.Exit(toolcli.ExitOK)
	}
	fmt.Fprintf(os.Stderr, "dev-helpers: start it as one of its tools: %s\n", toolList)
	os.Exit(toolcli.ExitUsage)
}
