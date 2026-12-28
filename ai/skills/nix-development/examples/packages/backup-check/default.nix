# Builds the `backup-check` command from the Python script here.
#
# Read the block after `in` at the end first. The build has two steps:
#
# 1. Run the tests, so a failing test stops the build and the deploy.
# 2. Install the command with its settings.
#
# Each step is defined above that block under the same name.
{
  # Programs the build and the command use, filled in by callPackage.
  lib,
  makeWrapper,
  python3,
  python3Packages,
  stdenvNoCC,
  curl,
  # Settings, given by the module that calls this package.
  reportUrl,
  lastRunFile,
}:
let
  # makeBinPath turns a list of packages into a PATH string of their
  # bin folders.
  programsOnPath = lib.makeBinPath [ curl ];

  # runHook preCheck and postCheck run any extra commands that
  # another file added before or after this phase.
  runTests = ''
    runHook preCheck
    pytest -q test_backup_check.py
    runHook postCheck
  '';

  # The command is a wrapper that starts the script with its programs
  # on PATH and each setting in a BACKUP_CHECK_* variable.
  installCommandWithSettings = ''
    runHook preInstall
    install -D -m 0755 backup_check.py "$out/libexec/backup_check.py"
    makeWrapper ${python3}/bin/python3 "$out/bin/backup-check" \
      --add-flags "$out/libexec/backup_check.py" \
      --prefix PATH : "${programsOnPath}" \
      --set BACKUP_CHECK_REPORT_URL "${reportUrl}" \
      --set BACKUP_CHECK_LAST_RUN "${lastRunFile}"
    runHook postInstall
  '';
in
# mkDerivation describes how to build the package. stdenvNoCC is the
# build setup without a C compiler, since nothing here is compiled.
stdenvNoCC.mkDerivation {
  pname = "backup-check";
  version = "0.1.0";
  # Copies this whole folder, the test file included, into the store.
  src = ./.;

  nativeBuildInputs = [ makeWrapper ];
  # Programs only the test phase needs; the command does not get them.
  nativeCheckInputs = [ python3Packages.pytest ];
  # A Python script needs no compile step, so skip the build phase.
  dontBuild = true;

  doCheck = true;
  checkPhase = runTests;
  installPhase = installCommandWithSettings;
}
