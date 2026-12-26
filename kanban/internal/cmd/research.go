package cmd

import (
	"errors"
	"io"
	"strconv"
	"strings"

	"github.com/spf13/cobra"

	"kanban/internal/card"
)

// The options card research takes besides its arguments.
type researchOptions struct {
	fromFile, why, by string
	session           sessionFlag
}

func newResearchCommand(e *env) *cobra.Command {
	var options researchOptions
	command := &cobra.Command{
		Use:   "research PROJECT [TITLE]",
		Short: "make a research card in active, with no approval step",
		Long: strings.Join([]string{
			"Makes a research card straight in",
			"active, since the user's request for",
			"research is the go-ahead. The card is a",
			"record only.",
			"",
			"A title that breaks a title rule is",
			"fixed instead of refused. Characters",
			"Obsidian refuses are dropped, a key",
			"such as GPT-4 becomes GPT 4, the first",
			"letter becomes a capital, and the title",
			"is cut at a word to " + strconv.Itoa(card.TitleLimit) + " characters.",
			"",
			"--from FILE takes the layout card new",
			"--help shows. Its kind is always",
			"research.",
		}, "\n"),
		// The help lines fit a 40-column phone screen.
		Example: "  card research DevEnv \"Compare tools\"\n  card research DevEnv --from card.md",
		Args:    requireArgsAndOptional("title", "project"),
		RunE: func(command *cobra.Command, args []string) error {
			title := ""
			if len(args) == 2 {
				title = args[1]
			}
			return runResearch(e, command.OutOrStdout(), args[0], title, len(args) == 2, options)
		},
	}
	flags := command.Flags()
	flags.StringVar(&options.fromFile, "from", "", "take the title and sections from FILE, laid out as card new --help shows")
	flags.StringVar(&options.why, "why", "", "a reason for the Log line")
	addSessionFlag(command, &options.session, "")
	addAuthorFlag(command, &options.by)
	return command
}

// Makes a research card in active and prints its file name without .md.
// It fixes the title, so it refuses only what no fix repairs, such as an
// unknown project.
func runResearch(e *env, out io.Writer, project, title string, hasTitle bool, options researchOptions) error {
	projects, err := openProjects(e)
	if err != nil {
		return err
	}
	hasFrom := options.fromFile != ""
	if hasTitle == hasFrom {
		return errors.New("give either a TITLE or --from FILE")
	}
	newCard := card.NewCard{Title: title}
	if hasFrom {
		if newCard, err = card.ReadNewCardFile(options.fromFile); err != nil {
			return err
		}
	}
	newCard.Kind = "research"
	newCard.Title = card.FixTitle(projects.Rules, newCard.Title)
	if err := card.RequirePassingTitle(projects.Rules, newCard.Title); err != nil {
		return err
	}
	author, err := findAuthor(e, options.by)
	if err != nil {
		return err
	}
	logText := card.FormatMoveLogText(card.Active, "research card by "+author, false, options.why)
	return createAndPrint(
		e,
		out,
		projects,
		project,
		newCard,
		card.Active,
		logText,
		options.session,
	)
}
