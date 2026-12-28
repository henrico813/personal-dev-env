package installer

import (
	"errors"
	"fmt"
	"os"
	"os/user"
	"time"

	"github.com/spf13/cobra"
	"pde-installer/internal/aqua"
	"pde-installer/internal/builds"
	chezmoibackend "pde-installer/internal/chezmoi"
	"pde-installer/internal/colorprofile"
	"pde-installer/internal/direct"
	"pde-installer/internal/fsutil"
	"pde-installer/internal/manifest"
	"pde-installer/internal/npm"
	"pde-installer/internal/profile"
	"pde-installer/internal/run"
	"pde-installer/internal/tmux"
	"pde-installer/internal/ubuntu"
)

// NewCommand builds the pde-installer command tree.
func NewCommand() *cobra.Command {
	var repoRoot string
	root := &cobra.Command{
		Use: "pde-installer", Short: "Reconcile the PDE development environment",
		Long: `Install and inspect the PDE development environment.`,
		Args: cobra.NoArgs, SilenceErrors: true, SilenceUsage: true,
		RunE: func(command *cobra.Command, _ []string) error { return command.Help() },
	}
	root.CompletionOptions.DisableDefaultCmd = true
	root.PersistentFlags().StringVar(&repoRoot, "repo-root", "", "personal-dev-env checkout")
	root.AddCommand(newMutatingCommand("install [terminal|client|full|i3|sway]", "Install pinned PDE components", &repoRoot, reconcile))
	root.AddCommand(readCommand("doctor", "Check host prerequisites and managed paths", &repoRoot, runDoctor))
	root.AddCommand(readCommand("list", "List ownership and installed state", &repoRoot, list))
	root.AddCommand(newVersionCommand())
	root.AddCommand(newUpdateCommand(&repoRoot))
	return root
}

func newMutatingCommand(use, description string, repoRoot *string, action func(config, run.Runner) error) *cobra.Command {
	var dryRun bool
	var requestedColorProfile string
	command := &cobra.Command{
		Use: use, Short: description, Args: cobra.MaximumNArgs(1),
		RunE: func(command *cobra.Command, args []string) error {
			if err := rejectUID(os.Geteuid(), command.Name()); err != nil {
				return err
			}
			if err := manifest.Validate(); err != nil {
				return err
			}
			config, err := detectConfig(*repoRoot)
			if err != nil {
				return err
			}
			runner := run.Runner{DryRun: dryRun, Stdout: command.OutOrStdout(), Stderr: command.ErrOrStderr()}
			if dryRun {
				pending, err := fsutil.HasPendingJournals(fsutil.JournalConfig{Home: config.Home})
				if err != nil {
					return err
				}
				if pending {
					return fmt.Errorf("pending filesystem recovery; rerun without --dry-run")
				}
				config, err = resolveInstallSelections(config, args, requestedColorProfile)
				if err != nil {
					return err
				}
				return action(config, runner)
			}
			lock, err := acquireInstallerLock(config.Home)
			if err != nil {
				return err
			}
			if err := fsutil.RecoverJournals(fsutil.JournalConfig{Home: config.Home}); err != nil {
				return errors.Join(err, lock.Close())
			}
			config, err = resolveInstallSelections(config, args, requestedColorProfile)
			if err != nil {
				return errors.Join(err, lock.Close())
			}
			return errors.Join(action(config, runner), lock.Close())
		},
	}
	command.Flags().BoolVar(&dryRun, "dry-run", false, "preview ordered actions without making changes")
	command.Flags().StringVar(&requestedColorProfile, "color-profile", "", "color profile: "+colorprofile.ValidValues)
	return command
}

func resolveInstallSelections(cfg config, args []string, requestedColorProfile string) (config, error) {
	var err error
	if cfg.Profile, err = resolveInstallArgument(cfg.Home, args); err != nil {
		return config{}, err
	}
	if cfg.Desktop, err = resolveInstallDesktop(cfg.Home, args); err != nil {
		return config{}, err
	}
	if cfg.ColorProfile, err = resolveColorProfile(cfg.Home, requestedColorProfile); err != nil {
		return config{}, err
	}
	if cfg.UpdateInterval, err = loadUpdateInterval(cfg.Home); err != nil {
		return config{}, err
	}
	if cfg.ExtraSkillsRepo, err = loadExtraSkillsRepo(cfg.Home); err != nil {
		return config{}, err
	}
	return cfg, nil
}

func rejectUID(uid int, command string) error {
	if uid == 0 {
		return fmt.Errorf("%s refuses UID 0; run as an unprivileged user", command)
	}
	return nil
}

// Returns flagRoot, else the saved install_path, so doctor and list check the
// installed checkout rather than whichever checkout holds the current folder.
// Returns "" to keep the current-folder search when PDE_REPO_ROOT is set or
// install_path is not a checkout.
func findInstalledRoot(flagRoot string) string {
	if flagRoot != "" || os.Getenv("PDE_REPO_ROOT") != "" {
		return flagRoot
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return ""
	}
	settings, err := readUpdateSettings(home)
	if err != nil {
		return ""
	}
	if root, ok := findRepositoryRoot(settings.InstallPath); ok {
		return root
	}
	return ""
}

func readCommand(name, description string, repoRoot *string, action func(config, run.Runner) error) *cobra.Command {
	return &cobra.Command{
		Use: name, Short: description, Args: cobra.NoArgs,
		RunE: func(command *cobra.Command, _ []string) error {
			config, err := detectConfig(findInstalledRoot(*repoRoot))
			if err != nil {
				return err
			}
			lock, err := acquireInstallerLock(config.Home)
			if err != nil {
				return err
			}
			if err := fsutil.RecoverJournals(fsutil.JournalConfig{Home: config.Home}); err != nil {
				return errors.Join(err, lock.Close())
			}
			config.Profile, err = resolveProfile(config.Home, "", readProfile)
			if err != nil {
				return errors.Join(err, lock.Close())
			}
			config.Desktop, err = loadDesktop(config.Home)
			if err != nil {
				return errors.Join(err, lock.Close())
			}
			config.ColorProfile, err = resolveColorProfile(config.Home, "")
			if err != nil {
				return errors.Join(err, lock.Close())
			}
			config.UpdateInterval, err = loadUpdateInterval(config.Home)
			if err != nil {
				return errors.Join(err, lock.Close())
			}
			return errors.Join(action(config, run.Runner{Stdout: command.OutOrStdout(), Stderr: command.ErrOrStderr()}), lock.Close())
		},
	}
}

func reconcile(config config, runner run.Runner) error {
	if err := config.validate(); err != nil {
		return err
	}
	// Warn before any stage runs, so the owner sees it before anything is replaced.
	warnReplacingBranch(config, runner)
	// Check before apt runs, so a refused install changes nothing.
	if config.Profile.Has(profile.Workstation) {
		if err := direct.New(config.Home, runner).RejectToolRemoval(config.Profile); err != nil {
			return err
		}
	}
	// APT owns system dependencies. Later stages journal changes below HOME.
	if err := ubuntu.New(config.Profile, config.Desktop, runner).Reconcile(); err != nil {
		return fmt.Errorf("Ubuntu packages: %w", err)
	}
	if err := runHostPreflight(config, runner, preflightQuiet); err != nil {
		return err
	}
	// Keep successful stages reversible until every stage succeeds.
	var journals []*fsutil.Journal
	fail := func(stage string, err error) error {
		failures := []error{err}
		for i := len(journals) - 1; i >= 0; i-- {
			if rollbackErr := journals[i].RollBack(); rollbackErr != nil {
				failures = append(failures, fmt.Errorf("rollback: %w", rollbackErr))
			}
		}
		return fmt.Errorf("%s: %w", stage, errors.Join(failures...))
	}
	tmuxJournal, err := tmux.New(config.Home, runner).Reconcile()
	if err != nil {
		return fail("tmux", err)
	}
	journals = append(journals, tmuxJournal)
	// Mark old hub folders before the local builds install a hub that ignores
	// unapproved rules. The marker needs no journal, since an older hub
	// ignores it.
	markedHubFolders := false
	if config.Profile.Has(profile.Development) {
		markedHubFolders, err = markHubFoldersForAdopt(config.Home, runner, time.Now())
		if err != nil {
			return fail("rules adopt marker", err)
		}
	}
	// Order matters: runtimes precede their package tools, and config precedes
	// builds that use files installed by chezmoi.
	buildManager := builds.New(config.Home, config.RepoRoot, runner)
	var directManager direct.Manager
	if config.Profile.Has(profile.Workstation) {
		directManager = direct.New(config.Home, runner)
		toolJournal, err := directManager.ReconcileTools(config.Profile)
		if err != nil {
			return fail("direct tools", err)
		}
		journals = append(journals, toolJournal)
	}
	aquaManager := aqua.New(config.Home, config.RepoRoot, config.Profile, runner)
	aquaJournal, err := aquaManager.Reconcile()
	if err != nil {
		return fail("Aqua", err)
	}
	journals = append(journals, aquaJournal)
	if config.Profile.Has(profile.Workstation) {
		npmJournal, err := npm.New(config.Home, config.RepoRoot, runner).Reconcile()
		if err != nil {
			return fail("npm", err)
		}
		journals = append(journals, npmJournal)
		directJournal, err := directManager.Reconcile()
		if err != nil {
			return fail("direct artifacts", err)
		}
		journals = append(journals, directJournal)
		buildJournal, err := buildManager.Reconcile(config.Profile)
		if err != nil {
			return fail("local builds", err)
		}
		journals = append(journals, buildJournal)
	}
	// The player's build packages came from the apt stage above.
	if config.Desktop != "" {
		playerJournal, err := buildManager.BuildWallpaperPlayer(config.Desktop)
		if err != nil {
			return fail("wallpaper player", err)
		}
		journals = append(journals, playerJournal)
	}
	migrationJournal, err := prepareLegacyConfig(config, runner)
	if err != nil {
		return fail("PDE config migration", err)
	}
	journals = append(journals, migrationJournal)
	if config.Profile.Has(profile.Workstation) {
		pluginJournal, err := buildManager.InstallPlugin("opencode-inline.nvim")
		if err != nil {
			return fail("opencode-inline.nvim", err)
		}
		journals = append(journals, pluginJournal)
	}
	chezmoiManager := chezmoibackend.New(
		config.Home,
		config.RepoRoot,
		config.AquaRoot,
		config.Profile,
		config.Desktop,
		config.ColorProfile,
		config.UpdateInterval,
		runner,
	)
	chezmoiManager.ExtraSkillsRepo = config.ExtraSkillsRepo
	chezmoiJournal, err := chezmoiManager.Apply()
	if err != nil {
		return fail("chezmoi", err)
	}
	journals = append(journals, chezmoiJournal)
	if config.Profile.Has(profile.Development) {
		blinkJournal, err := buildManager.BuildBlink()
		if err != nil {
			return fail("blink.cmp", err)
		}
		journals = append(journals, blinkJournal)
		regentJournal, err := buildManager.InstallRegent()
		if err != nil {
			return fail("regent", err)
		}
		journals = append(journals, regentJournal)
	}
	if err := fsutil.CommitJournals(journals...); err != nil {
		return fmt.Errorf("clean successful backups: %w", err)
	}
	// The stamp waits until the journals commit, so an install that fails
	// before then marks the hub folders again next time.
	if markedHubFolders {
		if err := writeAdoptStamp(config.Home); err != nil {
			return fmt.Errorf("rules adopt stamp: %w", err)
		}
	}
	// Record before the lesson render and the OpenCode refresh, so their
	// errors cannot leave the previous build's record in place.
	recordInstall(config, runner, time.Now())
	// Render after the chezmoi apply, which copies the empty Lessons sections,
	// and before the OpenCode refresh, whose errors return early.
	// Terminal installs no skills.
	if config.Profile.Has(profile.Workstation) {
		if err := renderSkillLessons(config.Home, runner); err != nil {
			return fmt.Errorf("skill lessons: %w", err)
		}
		// Needs the model-routing skill that the chezmoi apply installed.
		if err := checkModelRoutes(config.Home, runner, routeCheckLimit); err != nil {
			return fmt.Errorf("model routes: %w", err)
		}
	}
	// Runs after CommitJournals, which deletes the replaced binaries this looks for.
	refreshStaleProcesses(
		config.Home,
		runner,
	)
	if err := refreshOpenCodeServers(config.Home, runner); err != nil {
		return fmt.Errorf("refresh OpenCode servers: %w", err)
	}
	// Runs last, so a failed install keeps the old shell.
	setLoginShell(config, runner)
	return nil
}

// Makes zsh the current user's login shell, and only warns when that fails.
// The install is done by then, and an account outside /etc/passwd or a sudo
// with no terminal would fail the same way on every run.
func setLoginShell(config config, runner run.Runner) {
	account, err := user.Current()
	if err == nil {
		err = ubuntu.New(config.Profile, config.Desktop, runner).SetLoginShell(account.Username)
	}
	if err != nil {
		fmt.Fprintf(runner.Err(), "warning: login shell stays unchanged: %v\n", err)
	}
}
