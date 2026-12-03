package direct

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"time"

	"pde-installer/internal/fsutil"
	"pde-installer/internal/profile"
	"pde-installer/internal/run"
)

// Installs and activates the profile's release tools. Activation replaces
// the whole releases folder, so it deletes tools the profile leaves out.
func (m Manager) ReconcileTools(selected profile.Profile) (*fsutil.Journal, error) {
	tools, err := ListToolsFor(selected)
	if err != nil {
		return nil, err
	}
	return m.reconcileTools(tools)
}

// Brings the profile's direct-release tools up to date in fixed steps.
//
//  1. Update moshi-hook and restart its service.
//  2. Return when each tool is current.
//  3. Print the tool plan in a dry run.
//  4. Open staging for a workspace, stage folder, and journal.
//  5. Stage each tool release into the stage folder.
//  6. Write the tools state and verify the staged copy.
//  7. Activate the stage folder over the live one.
//  8. Activate each launcher in ~/.local/bin.
//  9. Verify the live tools and revert on failure.
func (m Manager) reconcileTools(tools []Tool) (*fsutil.Journal, error) {
	m.updateMoshiHook()
	current, err := m.isEachToolCurrent(tools)
	if err != nil {
		return nil, err
	}
	if current {
		return &fsutil.Journal{}, nil
	}
	if m.Runner.DryRun {
		if err := m.printToolPlan(tools); err != nil {
			return nil, err
		}
		return &fsutil.Journal{}, nil
	}

	root := m.ToolsRoot()
	parent := filepath.Dir(root)
	localBin := filepath.Join(m.Home, ".local", "bin")
	if err := fsutil.GuardHome(m.Home, parent, root, localBin); err != nil {
		return nil, err
	}
	workspace, journal, err := m.openStaging(parent)
	if err != nil {
		return nil, err
	}
	tracked := false
	defer func() {
		if !tracked {
			_ = journal.RollBack()
		}
	}()
	stage := filepath.Join(workspace, "releases")
	tools = append([]Tool(nil), tools...)
	for i, tool := range tools {
		if tools[i], err = m.stageToolRelease(workspace, stage, root, tool); err != nil {
			return nil, err
		}
	}
	if err := m.writeToolsState(stage, tools); err != nil {
		return nil, err
	}
	if err := m.verifyTools(stage, tools); err != nil {
		return nil, err
	}

	if err := journal.Activate(stage, root); err != nil {
		return nil, fmt.Errorf("activate direct tools: %w", err)
	}
	tracked = true
	if err := m.activateToolLaunchers(journal, workspace, localBin, root, tools); err != nil {
		return nil, err
	}
	if err := m.verifyTools(root, tools); err != nil {
		return nil, journal.Revert(err)
	}
	return journal, nil
}

// Asks the installed moshi-hook to update itself and restart its service, since
// it never moves on its own while its auto-update setting is ask or off. The
// command does nothing when already newest; a failed run is retried at the
// next install.
func (m Manager) updateMoshiHook() {
	moshi := filepath.Join(m.ToolsRoot(), "bin", "moshi-hook")
	_ = m.Runner.Run("update moshi-hook", run.Command{Name: moshi, Args: []string{"update"}})
	_ = m.Runner.Run("restart moshi-hook service", run.Command{Name: moshi, Args: []string{"service", "restart"}})
}

// Prints what a live run of reconcileTools would do, writing nothing to the
// filesystem.
func (m Manager) printToolPlan(tools []Tool) error {
	for _, tool := range tools {
		var plan string
		switch {
		case tool.ReleasesURL == "":
			plan = "download and verify " + tool.URL + " sha256=" + tool.SHA256
		case m.verifyTools(m.ToolsRoot(), []Tool{tool}) == nil:
			plan = "keep the installed " + tool.Name + ", which updates itself"
		default:
			plan = "download and verify " + tool.ReleasesURL + "/latest against that release's checksums.txt"
		}
		if err := m.Runner.Plan(plan, nil); err != nil {
			return err
		}
	}
	return m.Runner.Plan("atomically activate direct release tools", nil)
}

// Creates the temp workspace, an empty stage folder inside it, and the journal
// that deletes the workspace again; a failure here leaves nothing behind.
func (m Manager) openStaging(parent string) (string, *fsutil.Journal, error) {
	if err := os.MkdirAll(parent, 0o755); err != nil {
		return "", nil, fmt.Errorf("create direct tool parent: %w", err)
	}
	workspace, err := os.MkdirTemp(parent, ".tools-")
	if err != nil {
		return "", nil, fmt.Errorf("create direct tool workspace: %w", err)
	}
	journal, err := fsutil.NewJournal(fsutil.JournalConfig{Home: m.Home})
	if err != nil {
		_ = os.RemoveAll(workspace)
		return "", nil, err
	}
	if err := journal.AddCleanup(workspace); err != nil {
		_ = os.RemoveAll(workspace)
		return "", nil, err
	}
	if err := os.MkdirAll(filepath.Join(workspace, "releases", "bin"), 0o755); err != nil {
		_ = journal.RollBack()
		return "", nil, err
	}
	return workspace, journal, nil
}

// Places one tool's release in the staging folder and returns the entry for
// what it staged. For an unpinned tool it carries over a copy that still
// runs, and installs the newest release when that copy is missing or broken.
func (m Manager) stageToolRelease(workspace, stage, root string, tool Tool) (Tool, error) {
	if tool.ReleasesURL != "" && m.verifyTools(root, []Tool{tool}) == nil {
		// Activation replaces the whole folder, so carry over the copy the
		// tool may have updated itself. One that does not run is reinstalled.
		if err := fsutil.CopyTree(filepath.Join(root, tool.Directory), filepath.Join(stage, tool.Directory)); err != nil {
			return tool, fmt.Errorf("keep %s: %w", tool.Name, err)
		}
		return tool, createStagedLinks(stage, tool)
	}
	if tool.ReleasesURL != "" {
		var resolved Tool
		if err := m.Runner.Retry("resolve newest "+tool.Name, 3, func() error {
			var resolveErr error
			resolved, resolveErr = resolveLatest(tool)
			return resolveErr
		}); err != nil {
			return tool, fmt.Errorf("resolve %s: %w", tool.Name, err)
		}
		tool = resolved
	}
	if err := m.installTool(workspace, stage, tool); err != nil {
		return tool, fmt.Errorf("install %s: %w", tool.Name, err)
	}
	return tool, nil
}

// Points every launcher in ~/.local/bin at the activated tool folder, one
// journal step each. A launcher failure reverts every step the journal
// recorded, including the swap of the releases folder.
func (m Manager) activateToolLaunchers(journal *fsutil.Journal, workspace, localBin, root string, tools []Tool) error {
	if err := os.MkdirAll(localBin, 0o755); err != nil {
		return journal.Revert(fmt.Errorf("create local bin: %w", err))
	}
	for _, tool := range tools {
		for _, name := range tool.Links {
			stagedLink := filepath.Join(workspace, "."+name+"-link")
			if err := os.Symlink(filepath.Join(root, "bin", name), stagedLink); err != nil {
				return journal.Revert(fmt.Errorf("stage %s launcher: %w", name, err))
			}
			if err := journal.Activate(stagedLink, filepath.Join(localBin, name)); err != nil {
				return journal.Revert(fmt.Errorf("activate %s launcher: %w", name, err))
			}
		}
	}
	return nil
}

func (m Manager) installTool(workspace, stage string, tool Tool) error {
	archive := filepath.Join(workspace, tool.Archive)
	if err := fsutil.GuardHome(m.Home, workspace, archive, stage); err != nil {
		return err
	}
	if err := m.Runner.Retry("direct tool download "+tool.Name, 3, func() error {
		return fsutil.Download(tool.URL, archive, tool.SHA256)
	}); err != nil {
		return err
	}
	destination := filepath.Join(stage, tool.Directory)
	if err := os.MkdirAll(destination, 0o755); err != nil {
		return err
	}
	switch tool.Kind {
	case rustTool:
		extracted := filepath.Join(workspace, "rust-installer")
		if err := os.MkdirAll(extracted, 0o755); err != nil {
			return err
		}
		if err := m.extractTool(tool, archive, extracted); err != nil {
			return err
		}
		if err := os.Remove(archive); err != nil {
			return fmt.Errorf("remove %s archive: %w", tool.Name, err)
		}
		components := strings.Join([]string{"rustc", "rust-std-" + tool.Target, "cargo"}, ",")
		args := []string{filepath.Join(extracted, "install.sh"), "--prefix=" + destination, "--disable-ldconfig", "--components=" + components}
		if err := m.Runner.Run("install rust release", run.Command{Name: "sh", Args: args}); err != nil {
			return err
		}
		if err := os.RemoveAll(extracted); err != nil {
			return fmt.Errorf("remove rust installer: %w", err)
		}
	case archiveTool:
		if err := m.extractTool(tool, archive, destination); err != nil {
			return err
		}
		if tool.RootBinary {
			binary := filepath.Join(destination, "bin", tool.Binary)
			if err := os.MkdirAll(filepath.Dir(binary), 0o755); err != nil {
				return fmt.Errorf("create %s binary directory: %w", tool.Name, err)
			}
			if err := os.Rename(filepath.Join(destination, tool.Binary), binary); err != nil {
				return fmt.Errorf("stage %s executable: %w", tool.Name, err)
			}
			for _, name := range tool.Links {
				if name == tool.Binary {
					continue
				}
				if err := os.Symlink(tool.Binary, filepath.Join(filepath.Dir(binary), name)); err != nil {
					return fmt.Errorf("link %s executable: %w", name, err)
				}
			}
		}
		if err := os.Remove(archive); err != nil {
			return fmt.Errorf("remove %s archive: %w", tool.Name, err)
		}
	case fileTool:
		bin := filepath.Join(destination, "bin")
		if err := os.MkdirAll(bin, 0o755); err != nil {
			return err
		}
		target := filepath.Join(bin, tool.Binary)
		if err := os.Rename(archive, target); err != nil {
			return fmt.Errorf("stage %s executable: %w", tool.Name, err)
		}
		if err := os.Chmod(target, 0o755); err != nil {
			return fmt.Errorf("make %s executable: %w", tool.Name, err)
		}
	default:
		return fmt.Errorf("unsupported direct tool kind %d", tool.Kind)
	}
	return createStagedLinks(stage, tool)
}

func createStagedLinks(stage string, tool Tool) error {
	for _, name := range tool.Links {
		target := filepath.Join("..", tool.Directory, "bin", name)
		if err := os.Symlink(target, filepath.Join(stage, "bin", name)); err != nil {
			return fmt.Errorf("link %s: %w", name, err)
		}
	}
	return nil
}

func (m Manager) extractTool(tool Tool, archive, destination string) error {
	flag := "-xJf"
	if strings.HasSuffix(tool.Archive, ".tar.gz") {
		flag = "-xzf"
	}
	args := []string{flag, archive}
	if !tool.RootBinary {
		args = append(args, "--strip-components=1")
	}
	args = append(args, "-C", destination)
	return m.Runner.Run("extract "+tool.Name, run.Command{Name: "tar", Args: args})
}

func (m Manager) writeToolsState(stage string, tools []Tool) error {
	state := toolsState{Platform: runtime.GOOS + "/" + runtime.GOARCH, Tools: map[string]toolState{}}
	for _, tool := range tools {
		state.Tools[tool.Name] = toolState{Version: tool.Version, SHA256: tool.SHA256}
	}
	data, err := json.Marshal(state)
	if err != nil {
		return fmt.Errorf("encode direct tool state: %w", err)
	}
	if err := os.WriteFile(filepath.Join(stage, ".pde-state.json"), append(data, '\n'), 0o644); err != nil {
		return fmt.Errorf("write direct tool state: %w", err)
	}
	return nil
}

func (m Manager) isEachToolCurrent(tools []Tool) (bool, error) {
	data, err := os.ReadFile(filepath.Join(m.ToolsRoot(), ".pde-state.json"))
	if os.IsNotExist(err) {
		return false, nil
	}
	if err != nil {
		return false, fmt.Errorf("read direct tool state: %w", err)
	}
	var state toolsState
	if json.Unmarshal(data, &state) != nil || state.Platform != runtime.GOOS+"/"+runtime.GOARCH || len(state.Tools) != len(tools) {
		return false, nil
	}
	for _, tool := range tools {
		installed, ok := state.Tools[tool.Name]
		// An unpinned tool's version changes when it updates itself, so only that it runs is checked.
		if !ok || tool.ReleasesURL == "" && (installed.Version != tool.Version || installed.SHA256 != tool.SHA256) {
			return false, nil
		}
		launchersCurrent, err := m.hasCurrentLaunchers(tool)
		if err != nil {
			return false, err
		}
		if !launchersCurrent {
			return false, nil
		}
	}
	return m.verifyTools(m.ToolsRoot(), tools) == nil, nil
}

func (m Manager) hasCurrentLaunchers(tool Tool) (bool, error) {
	for _, name := range tool.Links {
		launcher := filepath.Join(m.Home, ".local", "bin", name)
		info, err := os.Lstat(launcher)
		if os.IsNotExist(err) || err == nil && info.Mode()&os.ModeSymlink == 0 {
			return false, nil
		}
		if err != nil {
			return false, fmt.Errorf("read %s launcher: %w", name, err)
		}
		target, err := os.Readlink(launcher)
		if err != nil {
			return false, fmt.Errorf("read %s launcher: %w", name, err)
		}
		if target != filepath.Join(m.ToolsRoot(), "bin", name) {
			return false, nil
		}
	}
	return true, nil
}

func (m Manager) verifyTools(root string, tools []Tool) error {
	environment := []string{"PATH=" + filepath.Join(root, "bin") + string(os.PathListSeparator) + os.Getenv("PATH")}
	for _, tool := range tools {
		for _, name := range tool.Links {
			path := filepath.Join(root, "bin", name)
			info, err := os.Stat(path)
			if err != nil {
				return fmt.Errorf("stat %s: %w", name, err)
			}
			if !info.Mode().IsRegular() || info.Mode()&0o111 == 0 {
				return fmt.Errorf("direct tool executable is invalid: %s", path)
			}
		}
		if tool.Kind == fileTool {
			digest, err := fsutil.HashFileSHA256(filepath.Join(root, tool.Directory, "bin", tool.Binary))
			if err != nil {
				return fmt.Errorf("hash %s: %w", tool.Name, err)
			}
			if digest != tool.SHA256 {
				return fmt.Errorf("%s executable checksum is %s, want %s", tool.Name, digest, tool.SHA256)
			}
			continue
		}
		output, err := m.Runner.Query("verify "+tool.Name, run.Command{Name: filepath.Join(root, "bin", tool.Binary), Args: tool.VersionArgs, Env: environment})
		if err != nil {
			return err
		}
		// A kept unpinned tool's version changes when it updates itself, so it only has to run.
		if tool.Version != "" && !hasToolVersion(string(output), tool) {
			return fmt.Errorf("%s version check returned %q, want %s", tool.Name, strings.TrimSpace(string(output)), tool.Version)
		}
	}
	return nil
}

// Returns tool set to the release named by ReleasesURL/latest/version.txt, with
// the checksum that release lists in its checksums.txt.
func resolveLatest(tool Tool) (Tool, error) {
	tag, err := fetchText(tool.ReleasesURL + "/latest/version.txt")
	if err != nil {
		return tool, err
	}
	tag = strings.TrimSpace(tag)
	if tag == "" || strings.ContainsAny(tag, "/ \t\n") {
		return tool, fmt.Errorf("unexpected latest version %q", tag)
	}
	sums, err := fetchText(tool.ReleasesURL + "/" + tag + "/checksums.txt")
	if err != nil {
		return tool, err
	}
	for _, line := range strings.Split(sums, "\n") {
		if fields := strings.Fields(line); len(fields) == 2 && fields[1] == tool.Archive {
			tool.Version = strings.TrimPrefix(tag, "v")
			tool.URL = tool.ReleasesURL + "/" + tag + "/" + tool.Archive
			tool.SHA256 = fields[0]
			return tool, nil
		}
	}
	return tool, fmt.Errorf("%s checksums.txt has no entry for %s", tag, tool.Archive)
}

func fetchText(url string) (string, error) {
	client := &http.Client{Timeout: time.Minute}
	response, err := client.Get(url)
	if err != nil {
		return "", err
	}
	defer func() { _ = response.Body.Close() }()
	if response.StatusCode < 200 || response.StatusCode >= 300 {
		return "", fmt.Errorf("download %s: HTTP %s", url, response.Status)
	}
	data, err := io.ReadAll(io.LimitReader(response.Body, 1<<20))
	return string(data), err
}

func hasToolVersion(output string, tool Tool) bool {
	wanted := tool.VersionPrefix + tool.Version
	trimmed := strings.TrimSpace(output)
	return trimmed == wanted || strings.HasPrefix(trimmed, wanted+" ") || strings.HasPrefix(trimmed, wanted+"\n")
}
