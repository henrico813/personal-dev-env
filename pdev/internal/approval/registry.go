package approval

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
)

// One file in ~/.config/pde/approval-adapters.d/. Only the installer and the
// user write these files, so a request never names the program that runs it.
type RegistryEntry struct {
	Tool    string `json:"tool"`
	Program string `json:"program"` // Absolute, since a relative path would start from the agent's request folder.
	// Arguments before "prepare" or "run", such as ["approval-adapter"].
	Args []string `json:"args"`
	File string   `json:"-"` // The file it came from, for error lines; empty for a built-in tool.
}

// Tools whose adapter is compiled into a pdev program, by that program's name.
// GitHub is the only one, so pull request approvals need no registry file.
var builtInAdapters = map[string]string{"github": "pde-gh"}

// Returns the exec adapter the registry names for tool. It refuses a built-in
// tool, a tool no file or more than one file names, and a program that is not
// an executable absolute path.
func FindAdapter(tool string) (Adapter, error) {
	entry, err := findEntry(tool)
	if err != nil {
		return nil, err
	}
	if program, isBuiltIn := builtInAdapters[tool]; isBuiltIn {
		return nil, fmt.Errorf("the %q adapter is built into %s, so no program is started for it", tool, program)
	}
	isAbsolute := filepath.IsAbs(entry.Program)
	canRun := IsExecutable(entry.Program)
	if !isAbsolute || !canRun {
		return nil, fmt.Errorf("%s: program %q is not an executable absolute path", entry.File, entry.Program)
	}
	return execAdapter{entry: entry}, nil
}

// Returns the name of the pdev program that runs tool's approved requests,
// started as NAME --pde-runner ID. It is the program a built-in adapter is
// compiled into, or the request program for a tool a registry file names.
func PickRunnerProgram(tool string) (string, error) {
	entry, err := findEntry(tool)
	if err != nil {
		return "", err
	}
	if _, isBuiltIn := builtInAdapters[tool]; isBuiltIn {
		return entry.Program, nil
	}
	return "request", nil
}

// Reports whether the registry still names program as the adapter of tool,
// as it did when a request was made.
func IsStillRegistered(tool, program string) bool {
	entry, err := findEntry(tool)
	return err == nil && entry.Program == program
}

// Returns the one entry for tool, a row of builtInAdapters or a registry
// file. A built-in tool reads no file, so no file can replace or break it.
func findEntry(tool string) (RegistryEntry, error) {
	if program, isBuiltIn := builtInAdapters[tool]; isBuiltIn {
		return RegistryEntry{Tool: tool, Program: program}, nil
	}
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

// Reads every registry file. A file that is not JSON fails every tool, since
// it may be the one that names the tool asked for.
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
		entries = append(entries, entry)
	}
	return entries, nil
}
