# Builds a file that lists the example module's units, to check that
# the module evaluates and its package builds.
#
# Run it from this folder, with the path of a Nixpkgs checkout:
#   nix-build --no-out-link check.nix --arg nixpkgs <path>
{ nixpkgs }:
let
  system = "x86_64-linux";
  pkgs = import nixpkgs { inherit system; };

  # The least a NixOS configuration needs to evaluate.
  minimalHost = {
    boot.loader.grub.device = "nodev";
    fileSystems."/" = {
      device = "/dev/example";
      fsType = "ext4";
    };
    system.stateVersion = "25.05";
  };

  exampleSettings = {
    services.backupCheck = {
      enable = true;
      reportUrl = "http://192.0.2.10:8080/backups";
    };
  };

  # import loads a Nix file and gives its value. eval-config.nix is the
  # NixOS function that merges a list of modules into one configuration.
  host = import (nixpkgs + "/nixos/lib/eval-config.nix") {
    inherit system;
    modules = [
      ./backup-check.nix
      minimalHost
      exampleSettings
    ];
  };
in
pkgs.writeText "backup-check-units" (
  builtins.toJSON {
    stateFolder = host.config.systemd.tmpfiles.rules;
    checkTimer = host.config.systemd.timers.backup-check.timerConfig;
    checkCommand = host.config.systemd.services.backup-check.serviceConfig.ExecStart;
    watchdogTimer = host.config.systemd.timers.backup-check-watchdog.timerConfig;
    watchdogCommand = host.config.systemd.services.backup-check-watchdog.serviceConfig.ExecStart;
  }
)
