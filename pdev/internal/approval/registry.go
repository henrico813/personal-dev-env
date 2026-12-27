package approval

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
)

// One file in ~/.config/pde/approval-adapters.d/. Only the installer and the
// user write these files, so a request never names the program that runs it.
type RegistryEntry struct {
	Tool    string `json:"tool"`
	Program string `json:"program"` // Absolute, since a relative path would start from the agent's request folder.
	// Arguments before "prepare" or "run", such as ["approval-adapter"].
	Args []string `json:"args"`
	File string   `json:"-"` // The file it came from, for error lines.
}

// Returns the exec adapter the registry names for tool. It refuses a tool no
// file or more than one file names, and a program that is not an executable
// absolute path.
func FindAdapter(tool string) (Adapter, error) {
	entry, err := findEntry(tool)
	if err != nil {
		return nil, err
	}
	isAbsolute := filepath.IsAbs(entry.Program)
	canRun := IsExecutable(entry.Program)
	if !isAbsolute || !canRun {
		return nil, fmt.Errorf("%s: program %q is not an executable absolute path", entry.File, entry.Program)
	}
	return execAdapter{entry: entry}, nil
}

// Reports whether the registry still names program as the adapter of tool,
// as it did when a request was made.
func isStillRegistered(tool, program string) bool {
	entry, err := findEntry(tool)
	return err == nil && entry.Program == program
}

// Returns the entry of the one registry file that names tool.
func findEntry(tool string) (RegistryEntry, error) {
	entries, err := loadRegistry()
	if err != nil {
		return RegistryEntry{}, err
	}
	var found []RegistryEntry
	for _, entry := range entries {
		if entry.Tool == tool {
			found = append(found, entry)
		}
	}
	switch len(found) {
	case 0:
		return RegistryEntry{}, fmt.Errorf("no approval adapter is registered for %q", tool)
	case 1:
		return found[0], nil
	}
	return RegistryEntry{}, fmt.Errorf("approval adapter %q is named in both %s and %s", tool, found[0].File, found[1].File)
}

// Reads every registry file, and fails every tool for a file that is not
// JSON, since it may name the tool asked for. A bad tool name in any file
// fails every tool too.
func loadRegistry() ([]RegistryEntry, error) {
	config, err := os.UserConfigDir()
	if err != nil {
		return nil, err
	}
	paths, err := filepath.Glob(filepath.Join(config, "pde", "approval-adapters.d", "*.json"))
	if err != nil {
		return nil, err
	}
	var entries []RegistryEntry
	for _, path := range paths {
		data, err := os.ReadFile(path)
		if err != nil {
			return nil, err
		}
		entry := RegistryEntry{File: path}
		if err := json.Unmarshal(data, &entry); err != nil {
			return nil, fmt.Errorf("%s: %w", path, err)
		}
		if !toolNamePattern.MatchString(entry.Tool) {
			return nil, fmt.Errorf("%s: tool %q must be 1 to 32 lowercase letters, digits, '.', '_' or '-', starting with a letter or digit", path, entry.Tool)
		}
		entries = append(entries, entry)
	}
	return entries, nil
}

// moshi-hook accepts a phone question's source only when it matches this
// pattern, and the tool name is that source.
var toolNamePattern = regexp.MustCompile(`^[a-z0-9][a-z0-9._-]{0,31}$`)
