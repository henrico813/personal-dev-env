package cmd

import (
	"fmt"
	"io"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"
	"unicode"

	"github.com/spf13/cobra"

	"kanban/internal/card"
)

func newSetCommand(e *env) *cobra.Command {
	var dependsOn, from string
	command := &cobra.Command{
		Use:     "set CARD_KEY (FIELD VALUE | --depends-on KEYS | --from FILE)",
		Short:   "change the title, the kind, the cards a card depends on, or the Context and criteria",
		Example: "  card set DEMO-001 title \"Retry failed uploads\"\n  card set DEMO-001 kind research\n  card set DEMO-003 --depends-on DEMO-001,DEMO-002\n  card set DEMO-001 --from rewrite.md",
		Args: func(command *cobra.Command, args []string) error {
			takesOnlyKey := command.Flags().Changed("depends-on") || command.Flags().Changed("from")
			if takesOnlyKey {
				return requireArgs("key")(command, args)
			}
			if err := requireArgs("key", "field", "value")(command, args); err != nil {
				return err
			}
			return checkChoice("field", args[1], []string{"title", "kind"})
		},
		RunE: func(command *cobra.Command, args []string) error {
			switch {
			case command.Flags().Changed("depends-on"):
				return runSetDependsOn(e, command.OutOrStdout(), args[0], dependsOn)
			case command.Flags().Changed("from"):
				return runSetFrom(e, command.OutOrStdout(), args[0], from)
			case args[1] == "kind":
				return runSetKind(e, command.OutOrStdout(), args[0], args[2])
			}
			return runSetTitle(e, command.OutOrStdout(), args[0], args[2])
		},
	}
	command.Flags().StringVar(&dependsOn, "depends-on", "", "replace depends_on with these card keys, split by commas or spaces; an empty value removes the field")
	command.Flags().StringVar(&from, "from", "", "replace the Context and Acceptance Criteria with those of FILE, laid out as card new --help shows")
	command.MarkFlagsMutuallyExclusive("depends-on", "from")
	return command
}

// Replaces the card's Context and Acceptance Criteria with those of a file
// in one write, adds one Log line and prints "<card key> Context and
// Acceptance Criteria replaced". A file that lacks either section is
// refused, so a rewrite never empties a card's criteria.
func runSetFrom(e *env, out io.Writer, cardKey, path string) error {
	projects, err := openProjects(e)
	if err != nil {
		return err
	}
	c, err := card.Find(projects, cardKey)
	if err != nil {
		return err
	}
	file, err := card.ReadNewCardFile(path)
	if err != nil {
		return err
	}
	contextBody, hasContext := file.Sections["Context"]
	criteria, hasCriteria := file.Sections["Acceptance Criteria"]
	if !hasContext || !hasCriteria {
		return fmt.Errorf("%s needs a Context and an Acceptance Criteria section", path)
	}
	line := fmt.Sprintf("- %s note (card set): Context and Acceptance Criteria replaced from a file", e.today.Format(time.DateOnly))
	_, err = card.Update(c, func(text string) (string, error) {
		text = card.ReplaceSection(text, "Context", contextBody)
		text = card.ReplaceSection(text, "Acceptance Criteria", criteria)
		return card.AddToSection(text, "Log", line), nil
	})
	if err != nil {
		return err
	}
	_, err = fmt.Fprintf(out, "%s Context and Acceptance Criteria replaced\n", c.CardKey)
	return err
}

// Writes the keys of the cards a card depends on and prints "<card key>
// depends_on <keys>", or removes the field for an empty value and prints
// "<card key> depends_on none".
func runSetDependsOn(e *env, out io.Writer, cardKey, value string) error {
	projects, err := openProjects(e)
	if err != nil {
		return err
	}
	c, err := card.Find(projects, cardKey)
	if err != nil {
		return err
	}
	keys := splitCardKeys(value)
	change := func(text string) (string, error) {
		if len(keys) == 0 {
			return card.RemoveField(text, "depends_on"), nil
		}
		return card.SetField(text, "depends_on", card.FieldValue{List: keys, IsList: true})
	}
	shown := "none"
	if len(keys) > 0 {
		shown = strings.Join(keys, ", ")
	}
	if _, err := card.Update(c, change); err != nil {
		return err
	}
	_, err = fmt.Fprintf(out, "%s depends_on %s\n", c.CardKey, shown)
	return err
}

// Splits KEYS on commas and spaces into upper-case card keys, each kept
// once in the order given, such as "demo-2, DEMO-1 demo-2" into DEMO-2
// and DEMO-1.
func splitCardKeys(value string) []string {
	isSeparator := func(r rune) bool { return r == ',' || unicode.IsSpace(r) }
	keys := []string{}
	for _, key := range strings.FieldsFunc(value, isSeparator) {
		if key = strings.ToUpper(key); !slices.Contains(keys, key) {
			keys = append(keys, key)
		}
	}
	return keys
}

// Sets the card's kind and prints "<card key> kind <kind>".
func runSetKind(e *env, out io.Writer, cardKey, kind string) error {
	projects, err := openProjects(e)
	if err != nil {
		return err
	}
	c, err := card.Find(projects, cardKey)
	if err != nil {
		return err
	}
	if !slices.Contains(card.Kinds, kind) {
		return fmt.Errorf("kind is one of %s", strings.Join(card.Kinds, ", "))
	}
	_, err = card.Update(c, func(text string) (string, error) {
		return card.SetField(text, "kind", card.FieldValue{Text: kind})
	})
	if err != nil {
		return err
	}
	_, err = fmt.Fprintf(out, "%s kind %s\n", c.CardKey, kind)
	return err
}

// Writes the new title, then renames the note to match it, and prints the
// new file name without .md.
func runSetTitle(e *env, out io.Writer, cardKey, value string) error {
	projects, err := openProjects(e)
	if err != nil {
		return err
	}
	c, err := card.Find(projects, cardKey)
	if err != nil {
		return err
	}
	title := strings.TrimSpace(value)
	if err := card.RequirePassingTitle(projects.Rules, title); err != nil {
		return err
	}
	fileName, err := card.MakeCardFileName(projects.Rules, c.CardKey, value)
	if err != nil {
		return err
	}
	newPath := filepath.Join(filepath.Dir(c.Path), fileName)
	if newPath != c.Path {
		if _, err := os.Stat(newPath); err == nil {
			return fmt.Errorf("%s already exists", fileName)
		}
	}
	_, err = card.Update(c, func(text string) (string, error) {
		return card.SetTitle(text, c.CardKey, title), nil
	})
	if err != nil {
		return err
	}
	if newPath != c.Path {
		if err := os.Rename(c.Path, newPath); err != nil {
			return err
		}
	}
	_, err = fmt.Fprintln(out, strings.TrimSuffix(fileName, filepath.Ext(fileName)))
	return err
}
