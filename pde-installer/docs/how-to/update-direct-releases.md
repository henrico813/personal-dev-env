# Update Direct Releases

Direct releases contain runtimes, Neovim, Keychain, Moshi Hook, Herdr, nobs, and
fonts. Client installs Neovim, Node, Herdr, nobs, and the fonts; terminal
installs skip them all.

## Tools and Runtimes

1. Change the version in `internal/manifest/manifest.go`.
2. Update architecture checksums in `internal/direct/tools.go`. Keychain uses
   one architecture-independent checksum. For nobs, copy both values
   from the release's `checksums.txt`.
3. If the upstream archive name, URL, directory layout, or version output
   changed, update its `Tool` entry there too.
4. Run:

   ```bash
   go test ./...
   PDE_TEST_OFFICIAL_TOOLS=1 go test ./internal/direct
   go run . install --dry-run --repo-root ..
   ```

## Fonts

1. Change each font version in `internal/manifest/manifest.go`.
2. Update archive names and checksums in `internal/direct/direct.go`.
3. Run the tests and preview above.

After `pde-installer` installs moshi-hook, pair once with `moshi-hook pair --token <token>`, run `moshi-hook install` to add the agent hooks, and run `moshi-hook service install` to start the background service.

moshi-hook has no pin. Its background service updates it by default, and `moshi-hook update` does the same by hand. Each `pde-installer install` runs `moshi-hook update` and `moshi-hook service restart`, so an old copy that still runs moves to the newest release. pde-installer downloads the newest release itself only when moshi-hook is missing or does not run, and checks it against that release's own `checksums.txt`.

After a nobs upgrade, each vault's broker keeps running the old image
until `nobs vault set` runs again for that vault, or until a stopped
broker is next started.

The backend verifies SHA-256 values before activation. It uses direct releases
for exact runtimes and layouts that other supported managers do not provide.
There is no direct-release-only command; bare `install` reconciles the saved
selection and skips the components that selection leaves out.
