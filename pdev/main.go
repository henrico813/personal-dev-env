// Package main is pde-pr-approve, where a human answers the approval requests
// of every registered tool in a terminal, a Herdr popup, or on the phone
// through Moshi. The program that files a request starts it for the popup, the
// phone question and the runner of the approved request.
package main

import (
	"os"

	"pdev/internal/cmd"
)

func main() {
	os.Exit(cmd.Main(os.Args))
}
