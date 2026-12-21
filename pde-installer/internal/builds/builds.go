package builds

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strings"

	"pde-installer/internal/fsutil"
	"pde-installer/internal/manifest"
	"pde-installer/internal/profile"
	"pde-installer/internal/run"
)

// Manager builds and installs repository artifacts for one installation.
type Manager struct {
	Home, RepoRoot string
	Runner         run.Runner
	blinkURL       string
	blinkSHA256    string
	python         string
	players        map[string]wallpaperPlayer // Keyed by the manifest item name.
}

type buildSpec struct {
	name, source, output string
	command              run.Command
	aliases              []string // Other names in ~/.local/bin, linked to name.
	verifyArg            string   // Argument that checks the built tool after activation, or empty for no check.
	pythonPackage        string   // Package that hashPythonSources reads for a packed Python tool, or empty.
}

// pde-gh runs the gh guard under gh or pde-gh-guard and asks for approval
// under pde-gh-write. Links keep one binary, so the names cannot drift apart.
var ghAliases = []string{"gh", "pde-gh-guard", "pde-gh-write"}

// dev-helpers runs each pde tool rewritten from shell under the tool's name.
var devHelperAliases = []string{"pde-check-branch"}

// Reconcile deletes these names from ~/.local/bin when the profile does not
// build them. hub-next was the Rust hub's old name, and client laptops no
// longer get hub, which was the Python hub there.
var droppedBuilds = []string{"hub-next", "hub"}

type buildState struct {
	Inputs     map[string]string `json:"inputs"`
	Toolchains map[string]string `json:"toolchains"`
}

type blinkState struct {
	ArchiveSHA256 string `json:"archive_sha256"`
	TreeSHA256    string `json:"tree_sha256"`
	RustVersion   string `json:"rust_version"`
	NvimVersion   string `json:"nvim_version"`
}

const (
	defaultBlinkURL    = "https://github.com/Saghen/blink.cmp/archive/2befba190e0ffa3692ab364f75604c9c2d248adf.tar.gz"
	defaultBlinkSHA256 = "25d47c66081f55bdd95d2952166aa48ad45c7bb5ebb1646678279f4d2ecc3868"
)

// A desktop's animated wallpaper player, built from a pinned source archive.
type wallpaperPlayer struct {
	url, sha256 string
	build       [][]string // Commands run in order in the extracted source.
	outputs     []string   // Built files, relative to the source, that go in ~/.local/bin.
	checkArg    string     // Argument that makes the installed player exit 0, or empty.
}

type playerState struct {
	ArchiveSHA256 string `json:"archive_sha256"`
}

// Each player was built on Ubuntu 24.04 with only its desktop's apt groups in
// profiles.yaml.
var wallpaperPlayers = map[string]wallpaperPlayer{
	// The original repository is archived with no tags. This fork commit has
	// tag v0.9's source in a smaller archive, without the demo gif.
	"xwinwrap": {
		url:     "https://github.com/mmhobi7/xwinwrap/archive/391519d3bb53e981218de41a37d1f0f95aef3d17.tar.gz",
		sha256:  "7e64bc455048bd10655b385591f4d738965c0048f80a405c55572f7674919bd7",
		build:   [][]string{{"make"}},
		outputs: []string{"xwinwrap"},
		// xwinwrap has no option that exits 0, so it rebuilds only when its pin
		// changes or its binary is missing or not executable.
	},
	"mpvpaper": {
		// Tag 1.9.
		url:    "https://github.com/GhostNaN/mpvpaper/archive/131a52c266d25262c62b85f52a4a978cafae6ee2.tar.gz",
		sha256: "f52f407dd210ba72f934e5a3ee35f88390da3fab27003218fc50da7e143f37ee",
		build: [][]string{
			{"meson", "setup", "build", "--buildtype=release"},
			{"ninja", "-C", "build"},
		},
		// mpvpaper runs mpvpaper-holder from the folder that holds its own
		// binary, so both go in ~/.local/bin.
		outputs:  []string{"build/mpvpaper", "build/mpvpaper-holder"},
		checkArg: "-h",
	},
}

// New returns a local build manager.
func New(home, repoRoot string, runner run.Runner) Manager {
	return Manager{
		Home:        home,
		RepoRoot:    repoRoot,
		Runner:      runner,
		blinkURL:    defaultBlinkURL,
		blinkSHA256: defaultBlinkSHA256,
		python:      "/usr/bin/python3",
		players:     wallpaperPlayers,
	}
}

// Reconcile rebuilds binaries when their source inputs change.
func (m Manager) Reconcile(selected profile.Profile) (*fsutil.Journal, error) {
	stageRoot := filepath.Join(m.Home, ".local", "state", "pde", "build-stage")
	specs := m.listBuildSpecs(selected, stageRoot)
	inputs, err := hashInputs(specs)
	if err != nil {
		return nil, err
	}
	if m.isCurrent(specs, inputs) {
		return &fsutil.Journal{}, nil
	}
	droppedFiles, err := m.findDroppedBuildFiles(specs)
	if err != nil {
		return nil, err
	}
	if m.Runner.DryRun {
		for _, spec := range specs {
			if err := m.Runner.Plan("build and atomically activate "+spec.name, nil); err != nil {
				return nil, err
			}
		}
		for _, path := range droppedFiles {
			if err := m.Runner.Plan("remove "+path, nil); err != nil {
				return nil, err
			}
		}
		return &fsutil.Journal{}, nil
	}
	if err := fsutil.GuardHome(m.Home, stageRoot, m.statePath(), filepath.Join(m.Home, ".local", "bin")); err != nil {
		return nil, err
	}
	if err := os.RemoveAll(stageRoot); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(stageRoot, 0o755); err != nil {
		return nil, err
	}
	tracked := false
	defer func() {
		if !tracked {
			_ = os.RemoveAll(stageRoot)
		}
	}()
	cargoTargets := map[string]string{
		"vibe":    filepath.Join(stageRoot, "vibe-target"),
		"glimmer": filepath.Join(stageRoot, "glimmer-target"),
		"hub":     filepath.Join(stageRoot, "hub-target"),
	}
	for _, spec := range specs {
		if err := fsutil.GuardHome(m.Home, stageRoot); err != nil {
			return nil, err
		}
		if err := m.Runner.Run("build "+spec.name, spec.command); err != nil {
			return nil, err
		}
	}
	for _, path := range []string{
		filepath.Join(stageRoot, "go-cache"),
		filepath.Join(stageRoot, "go-mod-cache"),
		filepath.Join(stageRoot, "cargo-home"),
	} {
		if err := os.RemoveAll(path); err != nil {
			return nil, fmt.Errorf("remove build cache %s: %w", path, err)
		}
	}
	journal, err := fsutil.NewJournal(fsutil.JournalConfig{Home: m.Home})
	if err != nil {
		return nil, err
	}
	for _, spec := range specs {
		staged := filepath.Join(stageRoot, "activate-"+spec.name)
		if err := copyExecutable(spec.output, staged); err != nil {
			return nil, journal.Revert(fmt.Errorf("stage %s: %w", spec.name, err))
		}
		// Journal activation uses staged; the original output is disposable.
		if err := os.Remove(spec.output); err != nil {
			return nil, journal.Revert(fmt.Errorf("remove %s build output: %w", spec.name, err))
		}
		if target := cargoTargets[spec.name]; target != "" {
			if err := os.RemoveAll(target); err != nil {
				return nil, journal.Revert(fmt.Errorf("remove %s build target: %w", spec.name, err))
			}
		}
		if err := journal.Activate(staged, filepath.Join(m.Home, ".local", "bin", spec.name)); err != nil {
			return nil, journal.Revert(fmt.Errorf("activate %s: %w", spec.name, err))
		}
		for _, alias := range spec.aliases {
			aliasStage := filepath.Join(stageRoot, "activate-"+alias)
			if err := os.Symlink(filepath.Join(m.Home, ".local", "bin", spec.name), aliasStage); err != nil {
				return nil, journal.Revert(fmt.Errorf("stage %s alias: %w", alias, err))
			}
			if err := journal.Activate(aliasStage, filepath.Join(m.Home, ".local", "bin", alias)); err != nil {
				return nil, journal.Revert(fmt.Errorf("activate %s alias: %w", alias, err))
			}
		}
		if !tracked {
			if err := journal.AddCleanup(stageRoot); err != nil {
				return nil, journal.Revert(err)
			}
			tracked = true
		}
	}
	for _, path := range droppedFiles {
		if err := removeWithBackup(journal, path); err != nil {
			return nil, journal.Revert(fmt.Errorf("remove %s: %w", path, err))
		}
	}
	for _, spec := range specs {
		if spec.verifyArg == "" {
			continue
		}
		if err := m.Runner.Run("verify "+spec.name, run.Command{Name: filepath.Join(m.Home, ".local", "bin", spec.name), Args: []string{spec.verifyArg}, Env: m.buildEnvironment()}); err != nil {
			return nil, journal.Revert(err)
		}
	}
	stateData, err := json.Marshal(buildState{Inputs: inputs, Toolchains: listToolchainVersions()})
	if err != nil {
		return nil, journal.Revert(fmt.Errorf("encode build state: %w", err))
	}
	stateStage := filepath.Join(stageRoot, "builds.json")
	if err := os.WriteFile(stateStage, append(stateData, '\n'), 0o644); err != nil {
		return nil, journal.Revert(fmt.Errorf("write build state: %w", err))
	}
	if err := journal.Activate(stateStage, m.statePath()); err != nil {
		return nil, journal.Revert(fmt.Errorf("activate build state: %w", err))
	}
	return journal, nil
}

// InstallPlugin copies a repository plugin's Lua runtime into the managed home.
func (m Manager) InstallPlugin(name string) (*fsutil.Journal, error) {
	if name == "" || name == "." || name == ".." || filepath.Base(name) != name {
		return nil, fmt.Errorf("invalid plugin name %q", name)
	}
	source := filepath.Join(m.RepoRoot, "nvim-plugins", name, "lua")
	destination := filepath.Join(m.Home, ".config", "nvim", "pack", "plugins", "start", name)
	return m.installCopy(name, source, destination, "lua")
}

// Copies the repository's regent extension to
// ~/.local/share/pde/regent, where the regent launcher loads it, so a
// running hub does not change when the checkout does.
func (m Manager) InstallRegent() (*fsutil.Journal, error) {
	source := filepath.Join(m.RepoRoot, "regent")
	destination := filepath.Join(m.Home, ".local", "share", "pde", "regent")
	return m.installCopy("regent", source, destination, "")
}

// Copies source into destination/<inside>, such as "lua" for a plugin,
// or into destination itself when inside is "". It swaps in destination
// whole through a journal, and changes nothing when the copy already
// matches source.
func (m Manager) installCopy(name, source, destination, inside string) (*fsutil.Journal, error) {
	sourceHash, err := hashTree(source)
	if err != nil {
		return nil, fmt.Errorf("hash %s source: %w", name, err)
	}
	if info, statErr := os.Lstat(destination); statErr == nil && info.IsDir() {
		installedHash, hashErr := hashTree(filepath.Join(destination, inside))
		if hashErr == nil && installedHash == sourceHash {
			return &fsutil.Journal{}, nil
		}
	} else if statErr != nil && !os.IsNotExist(statErr) {
		return nil, fmt.Errorf("inspect installed %s: %w", name, statErr)
	}
	if m.Runner.DryRun {
		if err := m.Runner.Plan("install and atomically activate "+name, nil); err != nil {
			return nil, err
		}
		return &fsutil.Journal{}, nil
	}
	stateDir := filepath.Join(m.Home, ".local", "state", "pde")
	if err := fsutil.GuardHome(m.Home, stateDir); err != nil {
		return nil, err
	}
	if err := fsutil.GuardHomeAllowLeafSymlink(m.Home, destination); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(stateDir, 0o755); err != nil {
		return nil, fmt.Errorf("create %s state directory: %w", name, err)
	}
	workspace, err := os.MkdirTemp(stateDir, ".install-copy-")
	if err != nil {
		return nil, fmt.Errorf("create %s staging directory: %w", name, err)
	}
	tracked := false
	defer func() {
		if !tracked {
			_ = os.RemoveAll(workspace)
		}
	}()
	stage := filepath.Join(workspace, "copy")
	if err := fsutil.CopyTree(source, filepath.Join(stage, inside)); err != nil {
		return nil, fmt.Errorf("stage %s: %w", name, err)
	}
	journal, err := fsutil.NewJournal(fsutil.JournalConfig{Home: m.Home})
	if err != nil {
		return nil, err
	}
	if err := journal.Activate(stage, destination); err != nil {
		return nil, journal.Revert(fmt.Errorf("activate %s: %w", name, err))
	}
	if err := journal.AddCleanup(workspace); err != nil {
		return nil, journal.Revert(err)
	}
	tracked = true
	return journal, nil
}

// BuildBlink builds and activates the pinned blink.cmp native library.
func (m Manager) BuildBlink() (*fsutil.Journal, error) {
	destination := filepath.Join(m.Home, ".config", "nvim", "pack", "plugins", "start", "blink.cmp")
	blinkLib := filepath.Join(m.Home, ".config", "nvim", "pack", "plugins", "start", "blink.lib")
	if m.Runner.DryRun {
		if err := m.Runner.Plan("download and verify "+m.blinkURL+" sha256="+m.blinkSHA256, nil); err != nil {
			return nil, err
		}
		if err := m.Runner.Plan("build, verify, and atomically activate complete blink.cmp plugin tree", nil); err != nil {
			return nil, err
		}
		return &fsutil.Journal{}, nil
	}
	statePath := filepath.Join(m.Home, ".local", "state", "pde", "blink.json")
	if data, err := os.ReadFile(statePath); err == nil {
		var state blinkState
		installedHash, hashErr := hashTree(destination)
		stateErr := json.Unmarshal(data, &state)
		// Reuse Blink only when its source, build inputs, and installed library match the recorded state.
		isCurrent := stateErr == nil &&
			hashErr == nil &&
			state.ArchiveSHA256 == m.blinkSHA256 &&
			state.TreeSHA256 == installedHash &&
			state.RustVersion == findManagedVersion("rust") &&
			state.NvimVersion == findManagedVersion("neovim") &&
			isRegularExecutable(filepath.Join(destination, "lib", "libblink_cmp_fuzzy.so"))
		if isCurrent {
			return &fsutil.Journal{}, nil
		}
	}
	stateDir := filepath.Dir(statePath)
	if err := fsutil.GuardHome(m.Home, stateDir, destination); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(stateDir, 0o755); err != nil {
		return nil, err
	}
	workspace, err := os.MkdirTemp(stateDir, ".blink-")
	if err != nil {
		return nil, err
	}
	tracked := false
	defer func() {
		if !tracked {
			_ = os.RemoveAll(workspace)
		}
	}()
	archive, stage := filepath.Join(workspace, "blink.tar.gz"), filepath.Join(workspace, "plugin")
	if err := fsutil.GuardHome(m.Home, workspace, archive, stage); err != nil {
		return nil, err
	}
	if err := m.Runner.Retry("blink.cmp download", 3, func() error {
		if err := fsutil.GuardHome(m.Home, workspace, archive); err != nil {
			return err
		}
		return fsutil.Download(m.blinkURL, archive, m.blinkSHA256)
	}); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(stage, 0o755); err != nil {
		return nil, err
	}
	if err := m.Runner.Run("extract blink.cmp", run.Command{Name: "tar", Args: []string{"-xzf", archive, "--strip-components=1", "-C", stage}}); err != nil {
		return nil, err
	}
	if err := os.Remove(archive); err != nil {
		return nil, fmt.Errorf("remove blink archive: %w", err)
	}
	target := filepath.Join(workspace, "target")
	command := run.Command{Name: filepath.Join(m.Home, ".local", "bin", "cargo"), Args: []string{"build", "--locked", "--release", "--target-dir", target}, Dir: stage, Env: m.buildEnvironment(workspace)}
	if err := fsutil.GuardHome(m.Home, workspace, stage, target); err != nil {
		return nil, err
	}
	if err := m.Runner.Run("build blink.cmp", command); err != nil {
		return nil, err
	}
	if err := copyExecutable(filepath.Join(target, "release", "libblink_cmp_fuzzy.so"), filepath.Join(stage, "lib", "libblink_cmp_fuzzy.so")); err != nil {
		return nil, err
	}
	nvim := filepath.Join(m.Home, ".local", "bin", "nvim")
	lua := "assert(require('blink.cmp').library_available(), 'blink native library unavailable')"
	verifyArgs := []string{
		"--headless",
		"-u", "NONE",
		"--cmd", "set runtimepath+=" + blinkLib,
		"--cmd", "set runtimepath+=" + stage,
		"-c", "lua " + lua,
		"-c", "qa",
	}
	verify := run.Command{Name: nvim, Args: verifyArgs, Env: m.buildEnvironment()}
	if err := m.Runner.Run("verify blink.cmp native library", verify); err != nil {
		return nil, err
	}
	for _, path := range []string{target, filepath.Join(workspace, "cargo-home")} {
		if err := os.RemoveAll(path); err != nil {
			return nil, fmt.Errorf("remove blink artifact %s: %w", path, err)
		}
	}
	treeHash, err := hashTree(stage)
	if err != nil {
		return nil, err
	}
	stateData, err := json.Marshal(blinkState{ArchiveSHA256: m.blinkSHA256, TreeSHA256: treeHash, RustVersion: findManagedVersion("rust"), NvimVersion: findManagedVersion("neovim")})
	if err != nil {
		return nil, err
	}
	stateStage := filepath.Join(workspace, "blink.json")
	if err := os.WriteFile(stateStage, append(stateData, '\n'), 0o644); err != nil {
		return nil, fmt.Errorf("write blink state: %w", err)
	}
	journal, err := fsutil.NewJournal(fsutil.JournalConfig{Home: m.Home})
	if err != nil {
		return nil, err
	}
	if err := journal.Activate(stage, destination); err != nil {
		return nil, err
	}
	if err := journal.AddCleanup(workspace); err != nil {
		return nil, journal.Revert(err)
	}
	tracked = true
	if err := journal.Activate(stateStage, statePath); err != nil {
		return nil, journal.Revert(fmt.Errorf("activate blink state: %w", err))
	}
	return journal, nil
}

// Builds the desktop's wallpaper player from its pinned archive into
// ~/.local/bin, or skips the build when the installed player is current. A
// desktop without a player gets an empty journal.
func (m Manager) BuildWallpaperPlayer(desktop profile.Desktop) (*fsutil.Journal, error) {
	name, player, err := m.findWallpaperPlayer(desktop)
	if err != nil {
		return nil, err
	}
	if name == "" {
		return &fsutil.Journal{}, nil
	}
	bin := filepath.Join(m.Home, ".local", "bin")
	statePath := filepath.Join(m.Home, ".local", "state", "pde", name+".json")
	if m.isPlayerCurrent(name, player, statePath) {
		return &fsutil.Journal{}, nil
	}
	if m.Runner.DryRun {
		if err := m.Runner.Plan("download and verify "+player.url+" sha256="+player.sha256, nil); err != nil {
			return nil, err
		}
		if err := m.Runner.Plan("build and atomically activate "+name, nil); err != nil {
			return nil, err
		}
		return &fsutil.Journal{}, nil
	}
	stateDir := filepath.Dir(statePath)
	if err := fsutil.GuardHome(m.Home, stateDir, bin); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(stateDir, 0o755); err != nil {
		return nil, err
	}
	workspace, err := os.MkdirTemp(stateDir, "."+name+"-")
	if err != nil {
		return nil, err
	}
	tracked := false
	defer func() {
		if !tracked {
			_ = os.RemoveAll(workspace)
		}
	}()
	archive, source := filepath.Join(workspace, name+".tar.gz"), filepath.Join(workspace, "source")
	if err := m.Runner.Retry(name+" download", 3, func() error {
		if err := fsutil.GuardHome(m.Home, workspace, archive); err != nil {
			return err
		}
		return fsutil.Download(player.url, archive, player.sha256)
	}); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(source, 0o755); err != nil {
		return nil, err
	}
	if err := m.Runner.Run("extract "+name, run.Command{Name: "tar", Args: []string{"-xzf", archive, "--strip-components=1", "-C", source}}); err != nil {
		return nil, err
	}
	for _, args := range player.build {
		if err := fsutil.GuardHome(m.Home, workspace, source); err != nil {
			return nil, err
		}
		if err := m.Runner.Run("build "+name, run.Command{Name: args[0], Args: args[1:], Dir: source, Env: m.buildEnvironment()}); err != nil {
			return nil, err
		}
	}
	stateData, err := json.Marshal(playerState{ArchiveSHA256: player.sha256})
	if err != nil {
		return nil, err
	}
	stateStage := filepath.Join(workspace, name+".json")
	if err := os.WriteFile(stateStage, append(stateData, '\n'), 0o644); err != nil {
		return nil, fmt.Errorf("write %s state: %w", name, err)
	}
	journal, err := fsutil.NewJournal(fsutil.JournalConfig{Home: m.Home})
	if err != nil {
		return nil, err
	}
	if err := journal.AddCleanup(workspace); err != nil {
		return nil, journal.Revert(err)
	}
	tracked = true
	for _, output := range player.outputs {
		destination := filepath.Join(bin, filepath.Base(output))
		if err := journal.Activate(filepath.Join(source, output), destination); err != nil {
			return nil, journal.Revert(fmt.Errorf("activate %s: %w", filepath.Base(output), err))
		}
	}
	if err := m.runPlayerCheck(name, player); err != nil {
		return nil, journal.Revert(err)
	}
	if err := journal.Activate(stateStage, statePath); err != nil {
		return nil, journal.Revert(fmt.Errorf("activate %s state: %w", name, err))
	}
	return journal, nil
}

// Returns the name and pinned source of the desktop's local manifest item, or
// an empty name when the desktop has none.
func (m Manager) findWallpaperPlayer(desktop profile.Desktop) (string, wallpaperPlayer, error) {
	for _, item := range manifest.ListItems() {
		if item.Owner != manifest.Local || desktop == "" || item.Desktop != desktop {
			continue
		}
		player, ok := m.players[item.Name]
		if !ok {
			return "", wallpaperPlayer{}, fmt.Errorf("no pinned source for %s", item.Name)
		}
		return item.Name, player, nil
	}
	return "", wallpaperPlayer{}, nil
}

// Reports whether the installed player came from the pinned archive and
// still passes its check.
func (m Manager) isPlayerCurrent(name string, player wallpaperPlayer, statePath string) bool {
	data, err := os.ReadFile(statePath)
	var state playerState
	if err != nil || json.Unmarshal(data, &state) != nil || state.ArchiveSHA256 != player.sha256 {
		return false
	}
	for _, output := range player.outputs {
		if !isRegularExecutable(filepath.Join(m.Home, ".local", "bin", filepath.Base(output))) {
			return false
		}
	}
	return m.runPlayerCheck(name, player) == nil
}

// Runs the installed player with its check argument. An apt update that
// removes a library the player linked makes this fail.
func (m Manager) runPlayerCheck(name string, player wallpaperPlayer) error {
	if player.checkArg == "" {
		return nil
	}
	_, err := m.Runner.Query("check "+name, run.Command{
		Name: filepath.Join(m.Home, ".local", "bin", name),
		Args: []string{player.checkArg},
		Env:  m.buildEnvironment(),
	})
	return err
}

// Probe reports build state without hiding filesystem errors.
func (m Manager) Probe(name string) (string, error) {
	path := filepath.Join(m.Home, ".local", "bin", name)
	info, err := os.Stat(path)
	if err != nil {
		if os.IsNotExist(err) {
			return "missing", nil
		}
		return "", fmt.Errorf("stat built binary %s: %w", name, err)
	}
	if info.Mode().IsRegular() && info.Mode()&0o111 != 0 && info.Size() > 0 {
		return "installed", nil
	}
	return "missing", nil
}

// BlinkStatus reports whether the native library is usable.
func (m Manager) BlinkStatus() (string, error) {
	path := filepath.Join(m.Home, ".config", "nvim", "pack", "plugins", "start", "blink.cmp", "lib", "libblink_cmp_fuzzy.so")
	info, err := os.Stat(path)
	if err != nil {
		if os.IsNotExist(err) {
			return "missing", nil
		}
		return "", fmt.Errorf("stat blink.cmp library: %w", err)
	}
	if info.Mode().IsRegular() && info.Mode()&0o111 != 0 && info.Size() > 0 {
		return "installed", nil
	}
	return "invalid", nil
}

// Returns the profile's local builds in build order, staged under stageRoot.
func (m Manager) listBuildSpecs(selected profile.Profile, stageRoot string) []buildSpec {
	goBinary := filepath.Join(m.Home, ".local", "bin", "go")
	cargo := filepath.Join(m.Home, ".local", "bin", "cargo")
	environment := m.buildEnvironment(stageRoot)
	specs := []buildSpec{
		{
			name:   "planner",
			source: filepath.Join(m.RepoRoot, "planner"),
			output: filepath.Join(stageRoot, "planner"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build", "-mod=readonly", "-o", filepath.Join(stageRoot, "planner"), "./main",
				},
				Dir: filepath.Join(m.RepoRoot, "planner"), Env: environment,
			},
			verifyArg: "help",
		},
		{
			name:   "card",
			source: filepath.Join(m.RepoRoot, "kanban"),
			output: filepath.Join(stageRoot, "card"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build", "-mod=readonly", "-o", filepath.Join(stageRoot, "card"), ".",
				},
				Dir: filepath.Join(m.RepoRoot, "kanban"), Env: environment,
			},
			verifyArg: "--help",
		},
		{
			name:   "opencode-inline-shim",
			source: filepath.Join(m.RepoRoot, "nvim-plugins", "opencode-inline.nvim"),
			output: filepath.Join(stageRoot, "opencode-inline-shim"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build", "-mod=readonly", "-o", filepath.Join(stageRoot, "opencode-inline-shim"), "./cmd/opencode-inline-shim",
				},
				Dir: filepath.Join(m.RepoRoot, "nvim-plugins", "opencode-inline.nvim"), Env: environment,
			},
			verifyArg: "--help",
		},
		{
			name:   "vibe",
			source: filepath.Join(m.RepoRoot, "vibe"),
			output: filepath.Join(stageRoot, "vibe-target", "release", "vibe"),
			command: run.Command{
				Name: cargo,
				Args: []string{
					"build", "--locked", "--release", "--target-dir", filepath.Join(stageRoot, "vibe-target"),
				},
				Dir: filepath.Join(m.RepoRoot, "vibe"), Env: environment,
			},
			verifyArg: "--help",
		},
		{
			name:   "pde-gh",
			source: filepath.Join(m.RepoRoot, "pdev"),
			output: filepath.Join(stageRoot, "pde-gh"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build", "-mod=readonly", "-o", filepath.Join(stageRoot, "pde-gh"), "./cmd/pde-gh",
				},
				Dir: filepath.Join(m.RepoRoot, "pdev"), Env: environment,
			},
			aliases: ghAliases,
			// pde-gh has no side-effect-free help mode, so it has no verifyArg.
		},
		{
			name:   "pde-pr-approve",
			source: filepath.Join(m.RepoRoot, "pdev"),
			output: filepath.Join(stageRoot, "pde-pr-approve"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build", "-mod=readonly", "-o", filepath.Join(stageRoot, "pde-pr-approve"), ".",
				},
				Dir: filepath.Join(m.RepoRoot, "pdev"), Env: environment,
			},
			// pde-pr-approve has no side-effect-free help mode either.
		},
		{
			name:   "request-approval",
			source: filepath.Join(m.RepoRoot, "pdev"),
			output: filepath.Join(stageRoot, "request-approval"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build", "-mod=readonly", "-o", filepath.Join(stageRoot, "request-approval"), "./cmd/request-approval",
				},
				Dir: filepath.Join(m.RepoRoot, "pdev"), Env: environment,
			},
			// request-approval has no help mode, so it has no verifyArg.
		},
		{
			name:   "glimmer",
			source: filepath.Join(m.RepoRoot, "glimmer"),
			output: filepath.Join(stageRoot, "glimmer-target", "release", "glimmer"),
			command: run.Command{
				Name: cargo,
				Args: []string{
					"build", "--locked", "--release", "--bin", "glimmer", "--target-dir", filepath.Join(stageRoot, "glimmer-target"),
				},
				Dir: filepath.Join(m.RepoRoot, "glimmer"), Env: environment,
			},
			verifyArg: "help",
		},
		{
			name:   "hub",
			source: filepath.Join(m.RepoRoot, "hub-rs"),
			output: filepath.Join(stageRoot, "hub-target", "release", "hub"),
			command: run.Command{
				Name: cargo,
				Args: []string{
					"build", "--locked", "--release", "--bin", "hub",
					"--target-dir", filepath.Join(stageRoot, "hub-target"),
				},
				Dir: filepath.Join(m.RepoRoot, "hub-rs"), Env: environment,
			},
			verifyArg: "--version",
		},
		{
			name:   "skill-lessons",
			source: filepath.Join(m.RepoRoot, "skill-lessons"),
			output: filepath.Join(stageRoot, "skill-lessons"),
			command: run.Command{
				Name: m.python,
				Args: []string{"-I", "build.py", filepath.Join(stageRoot, "skill-lessons")},
				Dir:  filepath.Join(m.RepoRoot, "skill-lessons"), Env: environment,
			},
			verifyArg:     "--version",
			pythonPackage: "skill_lessons",
		},
		{
			name:   "skill-fix",
			source: filepath.Join(m.RepoRoot, "skill-fix"),
			output: filepath.Join(stageRoot, "skill-fix"),
			command: run.Command{
				Name: m.python,
				Args: []string{
					"-I",
					"build.py",
					filepath.Join(stageRoot, "skill-fix"),
				},
				Dir: filepath.Join(m.RepoRoot, "skill-fix"),
				Env: environment,
			},
			verifyArg:     "--version",
			pythonPackage: "skill_fix",
		},
		{
			name:   "prs",
			source: filepath.Join(m.RepoRoot, "prs"),
			output: filepath.Join(stageRoot, "prs"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build",
					"-mod=readonly",
					"-o",
					filepath.Join(stageRoot, "prs"),
					"./main",
				},
				Dir: filepath.Join(m.RepoRoot, "prs"),
				Env: environment,
			},
			// prs _keys prints the key help without calling GitHub.
			verifyArg: "_keys",
		},
		{
			name:   "pde-x-watch",
			source: filepath.Join(m.RepoRoot, "pdev"),
			output: filepath.Join(stageRoot, "pde-x-watch"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build",
					"-mod=readonly",
					"-o",
					filepath.Join(stageRoot, "pde-x-watch"),
					"./cmd/pde-x-watch",
				},
				Dir: filepath.Join(m.RepoRoot, "pdev"),
				Env: environment,
			},
			// After an install, the installer runs each new tool once with
			// verifyArg, such as --help, to check that it starts. pde-x-watch
			// gets no such check, since it has no quick mode and would run
			// until logout.
		},
		{
			name:   "dev-helpers",
			source: filepath.Join(m.RepoRoot, "pdev"),
			output: filepath.Join(stageRoot, "dev-helpers"),
			command: run.Command{
				Name: goBinary,
				Args: []string{
					"build",
					"-mod=readonly",
					"-o",
					filepath.Join(stageRoot, "dev-helpers"),
					"./cmd/dev-helpers",
				},
				Dir: filepath.Join(m.RepoRoot, "pdev"),
				Env: environment,
			},
			aliases:   devHelperAliases,
			verifyArg: "--help",
		},
	}
	wanted := map[string]bool{}
	for _, item := range manifest.GroupByOwnerFor(selected, manifest.Local) {
		wanted[item.Name] = true
	}
	return slices.DeleteFunc(specs, func(spec buildSpec) bool {
		return !wanted[spec.name]
	})
}

func hashInputs(specs []buildSpec) (map[string]string, error) {
	inputs := map[string]string{}
	for _, spec := range specs {
		hash, err := spec.hashSource()
		if err != nil {
			return nil, err
		}
		inputs[spec.name] = hash
	}
	return inputs, nil
}

func (spec buildSpec) hashSource() (string, error) {
	if spec.pythonPackage != "" {
		return hashPythonSources(spec.source, spec.pythonPackage)
	}
	return hashTree(spec.source)
}

// Returns the existing files in ~/.local/bin that droppedBuilds says to
// delete for these specs.
func (m Manager) findDroppedBuildFiles(specs []buildSpec) ([]string, error) {
	built := map[string]bool{}
	for _, spec := range specs {
		built[spec.name] = true
	}
	var paths []string
	for _, name := range droppedBuilds {
		if built[name] {
			continue
		}
		path := filepath.Join(m.Home, ".local", "bin", name)
		if _, err := os.Lstat(path); os.IsNotExist(err) {
			continue
		} else if err != nil {
			return nil, err
		}
		paths = append(paths, path)
	}
	return paths, nil
}

// Deletes path after recording a copy in journal, so a rollback puts it back
// and a commit deletes the copy.
func removeWithBackup(journal *fsutil.Journal, path string) error {
	backup := fsutil.MakeBackupName(path)
	if err := fsutil.CopyPath(path, backup); err != nil {
		return err
	}
	if err := journal.RecordReplaced(path, backup); err != nil {
		return err
	}
	return os.Remove(path)
}

func findManagedVersion(name string) string {
	item, _ := manifest.Find(name, manifest.Direct)
	return item.Version
}

func listToolchainVersions() map[string]string {
	return map[string]string{"go": findManagedVersion("go"), "rust": findManagedVersion("rust")}
}

func (m Manager) isCurrent(specs []buildSpec, inputs map[string]string) bool {
	data, err := os.ReadFile(m.statePath())
	if err != nil {
		return false
	}
	var state buildState
	if json.Unmarshal(data, &state) != nil || len(state.Inputs) != len(inputs) || len(state.Toolchains) != len(listToolchainVersions()) {
		return false
	}
	for name, version := range listToolchainVersions() {
		if state.Toolchains[name] != version {
			return false
		}
	}
	for name, input := range inputs {
		if state.Inputs[name] != input || !isRegularExecutable(filepath.Join(m.Home, ".local", "bin", name)) {
			return false
		}
	}
	for _, spec := range specs {
		for _, alias := range spec.aliases {
			// A missing alias must trigger a rebuild even when sources are unchanged.
			target, err := os.Readlink(filepath.Join(m.Home, ".local", "bin", alias))
			if err != nil || target != filepath.Join(m.Home, ".local", "bin", spec.name) {
				return false
			}
		}
	}
	return true
}

func (m Manager) statePath() string {
	return filepath.Join(m.Home, ".local", "state", "pde", "builds.json")
}

func (m Manager) buildEnvironment(stage ...string) []string {
	path := filepath.Join(m.Home, ".local", "bin") + string(os.PathListSeparator) + os.Getenv("PATH")
	environment := []string{"PATH=" + path}
	if len(stage) > 0 {
		environment = append(
			environment,
			"GOCACHE="+filepath.Join(stage[0], "go-cache"),
			"GOMODCACHE="+filepath.Join(stage[0], "go-mod-cache"),
			// Go makes module folders read-only, which stops the stage's removal.
			"GOFLAGS=-modcacherw",
			"CARGO_HOME="+filepath.Join(stage[0], "cargo-home"),
		)
	}
	return environment
}

func hashTree(root string) (string, error) {
	var paths []string
	err := filepath.WalkDir(root, func(path string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if entry.IsDir() && path != root {
			// A pytest or ruff run in a checkout writes the last three, which must not rebuild every tool.
			switch entry.Name() {
			case ".git", "target", "__pycache__", ".pytest_cache", ".ruff_cache":
				return filepath.SkipDir
			}
		}
		if entry.Type().IsRegular() {
			paths = append(paths, path)
		}
		return nil
	})
	if err != nil {
		return "", err
	}
	return hashFiles(root, paths)
}

// Only build.py and the regular .py files that build.py packs count, so
// __pycache__, .venv, tests and editor lock links do not rebuild every tool,
// vibe's long release build included.
func hashPythonSources(root, pkg string) (string, error) {
	var paths []string
	err := filepath.WalkDir(
		filepath.Join(root, "src", pkg),
		func(path string, entry fs.DirEntry, walkErr error) error {
			if walkErr != nil {
				return walkErr
			}
			if entry.Type().IsRegular() && strings.HasSuffix(entry.Name(), ".py") {
				paths = append(paths, path)
			}
			return nil
		},
	)
	hash := ""
	if err == nil {
		hash, err = hashFiles(root, append(paths, filepath.Join(root, "build.py")))
	}
	if err != nil {
		return "", fmt.Errorf(
			"hash %s sources: %w",
			filepath.Base(root),
			err,
		)
	}
	return hash, nil
}

func hashFiles(root string, paths []string) (string, error) {
	sort.Strings(paths)
	hash := sha256.New()
	for _, path := range paths {
		relative, _ := filepath.Rel(root, path)
		_, _ = io.WriteString(hash, relative+"\x00")
		file, err := os.Open(path)
		if err != nil {
			return "", err
		}
		_, copyErr := io.Copy(hash, file)
		closeErr := file.Close()
		if copyErr != nil {
			return "", copyErr
		}
		if closeErr != nil {
			return "", closeErr
		}
	}
	return hex.EncodeToString(hash.Sum(nil)), nil
}

// Lstat, so a link left by another installer, such as uv, counts as stale and
// the next install replaces it with the built file.
func isRegularExecutable(path string) bool {
	info, err := os.Lstat(path)
	return err == nil && info.Mode().IsRegular() && info.Mode()&0o111 != 0 && info.Size() > 0
}

func copyExecutable(source, destination string) error {
	input, err := os.Open(source)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(destination), 0o755); err != nil {
		_ = input.Close()
		return err
	}
	output, err := os.OpenFile(destination, os.O_CREATE|os.O_TRUNC|os.O_WRONLY, 0o755)
	if err != nil {
		_ = input.Close()
		return err
	}
	_, copyErr := output.ReadFrom(input)
	inputErr, outputErr := input.Close(), output.Close()
	if copyErr != nil {
		return copyErr
	}
	if inputErr != nil {
		return inputErr
	}
	return outputErr
}
