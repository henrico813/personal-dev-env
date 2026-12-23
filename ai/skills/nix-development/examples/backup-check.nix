# Runs a daily check of the backup folder and reports each failure.
#
# Read the block after `in` at the end first. It gives the host's
# settings and then the systemd parts, in the order the host uses them:
#
# 1. Create the state folder at boot.
# 2. Start the check each day at 03:45.
# 3. Run the checker, which reports failures.
# 4. Start the watchdog each day at 04:15.
# 5. Report a missed check.
#
# Each part is defined above that block under the same name. The
# checker is a package in ./packages.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  # The host provides the following settings for the backup check.
  hostSettings = {
    enable = lib.mkEnableOption "the daily backup check";

    reportUrl = lib.mkOption {
      type = lib.types.str;
      example = "http://192.0.2.10:8080/backups";
      description = "URL that receives each failure.";
    };
  };

  # The values the host gave for the options above. The config argument
  # holds the merged values of every module.
  settings = config.services.backupCheck;

  # The folder is not on the backup disk, so a failed disk cannot
  # erase the record of the last run. rec lets lastRun use folder.
  fixedPaths = rec {
    folder = "/var/lib/backup-check";
    lastRun = "${folder}/last-run.json";
  };

  # callPackage calls the function in the package's default.nix. It
  # fills in programs such as python3 by name, and these settings.
  checker = pkgs.callPackage ./packages/backup-check {
    reportUrl = settings.reportUrl;
    lastRunFile = fixedPaths.lastRun;
  };

  # Persistent runs a missed timer at the next boot.
  startDaily =
    { at, unit }:
    {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnCalendar = "*-*-* ${at}";
        Persistent = true;
        Unit = unit;
      };
    };

  # A systemd-tmpfiles line: d makes a folder with this mode, owner
  # and group, and - means it is never cleaned up.
  createStateFolder = "d ${fixedPaths.folder} 0700 root root -";

  startCheckDaily = startDaily {
    at = "03:45:00";
    unit = "backup-check.service";
  };

  runChecker = {
    description = "Check the backup folder";
    serviceConfig = {
      Type = "oneshot";
      ExecStart = "${checker}/bin/backup-check";
    };
  };

  startWatchdogDaily = startDaily {
    at = "04:15:00";
    unit = "backup-check-watchdog.service";
  };

  # A timer that never fires reports nothing, so only the watchdog can
  # report it.
  reportMissedCheck = {
    description = "Report a missed backup check";
    serviceConfig = {
      Type = "oneshot";
      ExecStart = "${checker}/bin/backup-check --watchdog";
    };
  };
in
{
  options.services.backupCheck = hostSettings;

  # mkIf leaves every part out unless the host sets enable.
  config = lib.mkIf settings.enable {
    systemd.tmpfiles.rules = [ createStateFolder ];
    systemd.timers.backup-check = startCheckDaily;
    systemd.services.backup-check = runChecker;
    systemd.timers.backup-check-watchdog = startWatchdogDaily;
    systemd.services.backup-check-watchdog = reportMissedCheck;
  };
}
