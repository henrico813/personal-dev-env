package direct

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"

	"pde-installer/internal/fsutil"
	"pde-installer/internal/manifest"
	"pde-installer/internal/profile"
	"pde-installer/internal/run"
)

type toolKind uint8

const (
	archiveTool toolKind = iota + 1
	rustTool
	fileTool
)

// Tool identifies one platform-specific release archive.
type Tool struct {
	Name, Version, Archive, URL, SHA256 string
	Directory, Binary, VersionPrefix    string
	Target                              string
	Links                               []string
	VersionArgs                         []string
	Kind                                toolKind
	RootBinary                          bool
	// CDN folder that holds every release. Setting it leaves the tool unpinned,
	// because old releases disappear from the CDN and the tool updates itself.
	ReleasesURL string
}

type toolState struct {
	Version string `json:"version"`
	SHA256  string `json:"sha256"`
}

type toolsState struct {
	Platform string               `json:"platform"`
	Tools    map[string]toolState `json:"tools"`
}

// Returns direct-release tools for the current platform.
func ListTools() ([]Tool, error) {
	return listToolsForPlatform(runtime.GOOS, runtime.GOARCH)
}

func listToolsForPlatform(goos, goarch string) ([]Tool, error) {
	if goos != "linux" {
		return nil, fmt.Errorf("direct tools do not support %s/%s", goos, goarch)
	}

	var nvimArch, rustArch, nodeArch, moshiArch, herdrArch string
	var checksums map[string]string
	switch goarch {
	case "amd64":
		nvimArch, rustArch, nodeArch, moshiArch, herdrArch = "x86_64", "x86_64", "x64", "x86_64", "x86_64"
		checksums = map[string]string{
			"neovim": "c441b547142860bf01bcce39e36cbed185c41112813e15443b16e5237750724d",
			"go":     "1153d3d50e0ac764b447adfe05c2bcf08e889d42a02e0fe0259bd47f6733ad7f",
			"rust":   "c295047583a56238ea06b43f849f4b877fa12bfd4c7103f8d9a74c94c9c4e108",
			"node":   "d804845d34eddc21dc1092b519d643ef40b1f58ec5dec5c22b1f4bd8fabde6c9",
			"herdr":  "2a02fed16beb651ef006e1d43f048f652ca4dc58ad053cd2d44450563d5c54b7",
			"nobs":   "555a1925094e08e5efc239e96acdf279615cad4b4848a5b4f40e7e7aa2a8be01",
		}
	case "arm64":
		nvimArch, rustArch, nodeArch, moshiArch, herdrArch = "arm64", "aarch64", "arm64", "arm64", "aarch64"
		checksums = map[string]string{
			"neovim": "e055af73fa9c72b37456da8d204fa5c09850bc07e80e9176fe3b87d4afb7a3fc",
			"go":     "ef758ae7c6cf9267c9c0ef080b8965f453d89ab2d25d9eb22de4405925238768",
			"rust":   "371eadcca97062219cbd8593628eb5d2802bc370515d085fedce1b56b2baed57",
			"node":   "524659219d6a207a7400f2bde15d19ba060ffbe0d32a8643319ad67e3bb64c78",
			"herdr":  "f4ccf4de745f2cb9a39a983e9ba3703dad50ec2a58dea83026ceab721bbd8d9e",
			"nobs":   "9e8887d28b9727d984725a6eb146998b16d6e1d3f787f89f67922395290b7dd2",
		}
	default:
		return nil, fmt.Errorf("direct tools do not support %s/%s", goos, goarch)
	}

	version := func(name string) string {
		item, _ := manifest.Find(name, manifest.Direct)
		return item.Version
	}
	nvimVersion, goVersion := version("neovim"), version("go")
	rustVersion, nodeVersion := version("rust"), version("node")
	herdrVersion := version("herdr")
	nobsVersion := version("nobs")
	nvimArchive := "nvim-linux-" + nvimArch + ".tar.gz"
	goArchive := "go" + goVersion + ".linux-" + goarch + ".tar.gz"
	rustArchive := "rust-" + rustVersion + "-" + rustArch + "-unknown-linux-gnu.tar.xz"
	nodeArchive := "node-v" + nodeVersion + "-linux-" + nodeArch + ".tar.xz"
	moshiArchive := "moshi-hook_Linux_" + moshiArch + ".tar.gz"
	herdrArchive := "herdr-linux-" + herdrArch
	nobsAsset := "nobs_linux_" + goarch
	return []Tool{
		{Name: "neovim", Version: nvimVersion, Archive: nvimArchive, URL: "https://github.com/neovim/neovim/releases/download/v" + nvimVersion + "/" + nvimArchive, SHA256: checksums["neovim"], Directory: "neovim", Binary: "nvim", VersionPrefix: "NVIM v", Links: []string{"nvim"}, VersionArgs: []string{"--version"}, Kind: archiveTool},
		{Name: "go", Version: goVersion, Archive: goArchive, URL: "https://go.dev/dl/" + goArchive, SHA256: checksums["go"], Directory: "go", Binary: "go", VersionPrefix: "go version go", Links: []string{"go", "gofmt"}, VersionArgs: []string{"version"}, Kind: archiveTool},
		{Name: "rust", Version: rustVersion, Archive: rustArchive, URL: "https://static.rust-lang.org/dist/" + rustArchive, SHA256: checksums["rust"], Directory: "rust", Binary: "rustc", VersionPrefix: "rustc ", Target: rustArch + "-unknown-linux-gnu", Links: []string{"cargo", "rustc", "rustdoc"}, VersionArgs: []string{"--version"}, Kind: rustTool},
		{Name: "node", Version: nodeVersion, Archive: nodeArchive, URL: "https://nodejs.org/dist/v" + nodeVersion + "/" + nodeArchive, SHA256: checksums["node"], Directory: "node", Binary: "node", VersionPrefix: "v", Links: []string{"corepack", "node", "npm", "npx"}, VersionArgs: []string{"--version"}, Kind: archiveTool},
		{Name: "keychain", Version: version("keychain"), Archive: "keychain-2.9.8", URL: "https://github.com/danielrobbins/keychain/releases/download/2.9.8/keychain", SHA256: "f8b4e8a2a630907bb81737d455a2dec2cb8308e3210840665239ef9c49bbeadb", Directory: "keychain", Binary: "keychain", VersionPrefix: "keychain ", Links: []string{"keychain"}, VersionArgs: []string{"--version"}, Kind: fileTool},
		{Name: "moshi-hook", Archive: moshiArchive, ReleasesURL: "https://cdn.getmoshi.app/hook", Directory: "moshi-hook", Binary: "moshi-hook", VersionPrefix: "moshi-hook ", Links: []string{"moshi-hook", "moshi"}, VersionArgs: []string{"version"}, Kind: archiveTool, RootBinary: true},
		{Name: "herdr", Version: herdrVersion, Archive: herdrArchive, URL: "https://github.com/herdrdev/herdr/releases/download/" + herdrVersion + "/" + herdrArchive, SHA256: checksums["herdr"], Directory: "herdr", Binary: "herdr", Links: []string{"herdr"}, Kind: fileTool},
		{Name: "nobs", Version: nobsVersion, Archive: nobsAsset, URL: "https://github.com/henrico813/nobs/releases/download/" + nobsVersion + "/" + nobsAsset, SHA256: checksums["nobs"], Directory: "nobs", Binary: "nobs", Links: []string{"nobs"}, Kind: fileTool},
	}, nil
}

// Returns the release tools that the manifest marks for the profile.
func ListToolsFor(selected profile.Profile) ([]Tool, error) {
	tools, err := ListTools()
	if err != nil {
		return nil, err
	}
	wanted := map[string]bool{}
	for _, item := range manifest.GroupByOwnerFor(selected, manifest.Direct) {
		wanted[item.Name] = true
	}
	var result []Tool
	for _, tool := range tools {
		if wanted[tool.Name] {
			result = append(result, tool)
		}
	}
	return result, nil
}

// Returns an error naming installed release tools the profile leaves out,
// because installing the profile would delete them.
func (m Manager) RejectToolRemoval(selected profile.Profile) error {
	known, err := ListTools()
	if err != nil {
		return err
	}
	profileTools, err := ListToolsFor(selected)
	if err != nil {
		return err
	}
	inProfile := map[string]bool{}
	for _, tool := range profileTools {
		inProfile[tool.Name] = true
	}
	var leftOut []string
	for _, tool := range known {
		if !inProfile[tool.Name] {
			leftOut = append(leftOut, tool.Name)
		}
	}
	// Full leaves out no tool, so it skips the state file, and reconcileTools
	// still repairs a corrupt one.
	if len(leftOut) == 0 {
		return nil
	}
	data, err := os.ReadFile(filepath.Join(m.ToolsRoot(), ".pde-state.json"))
	if os.IsNotExist(err) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("read direct tool state: %w", err)
	}
	var state toolsState
	if err := json.Unmarshal(data, &state); err != nil {
		return fmt.Errorf("parse direct tool state: %w", err)
	}
	var removed []string
	for _, name := range leftOut {
		if _, installed := state.Tools[name]; installed {
			removed = append(removed, name)
		}
	}
	if len(removed) == 0 {
		return nil
	}
	return fmt.Errorf(
		"installing %s would delete %s from %s; run pde-installer install full, or delete that folder first to give them up",
		selected,
		strings.Join(removed, ", "),
		m.ToolsRoot(),
	)
}

// ToolsRoot returns the managed direct-release prefix.
func (m Manager) ToolsRoot() string {
	return filepath.Join(m.Home, ".local", "share", "pde", "releases")
}

// Reports the installed version and state of a direct tool.
func (m Manager) ProbeTool(name string) (string, string, error) {
	tools, err := ListTools()
	if err != nil {
		return "", "", err
	}
	for _, tool := range tools {
		if tool.Name != name {
			continue
		}
		launchersCurrent, err := m.hasCurrentLaunchers(tool)
		if err != nil {
			return "", "", err
		}
		if !launchersCurrent {
			return "", "missing", nil
		}
		binary := filepath.Join(m.ToolsRoot(), "bin", tool.Binary)
		if _, err := os.Stat(binary); os.IsNotExist(err) {
			return "", "missing", nil
		} else if err != nil {
			return "", "", fmt.Errorf("stat %s: %w", name, err)
		}
		if tool.Kind == fileTool {
			digest, err := fsutil.HashFileSHA256(filepath.Join(m.ToolsRoot(), tool.Directory, "bin", tool.Binary))
			if err != nil {
				return "", "", fmt.Errorf("hash %s: %w", name, err)
			}
			if digest == tool.SHA256 {
				return tool.Version, "current", nil
			}
			return "", "outdated", nil
		}
		output, err := m.Runner.Query("read "+name+" version", run.Command{Name: binary, Args: tool.VersionArgs, Env: []string{"PATH=" + filepath.Join(m.ToolsRoot(), "bin") + string(os.PathListSeparator) + os.Getenv("PATH")}})
		if err != nil {
			return "", "broken", err
		}
		installed := strings.TrimSpace(strings.SplitN(string(output), "\n", 2)[0])
		// An unpinned tool's version changes when it updates itself, so whatever runs is current.
		if tool.ReleasesURL != "" {
			return strings.TrimPrefix(installed, tool.VersionPrefix), "current", nil
		}
		if hasToolVersion(string(output), tool) {
			return tool.Version, "current", nil
		}
		return installed, "outdated", nil
	}
	return "", "", fmt.Errorf("unknown direct tool %q", name)
}
