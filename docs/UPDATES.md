# ExUI releases and recovery

## ExUI Native

[Native previews](https://github.com/MohaMehrzad/ExUI/releases/tag/native-v0.1.1) use tags beginning with `native-v` and ship as disk images. The native app version and the Rust service version are independent. **ExUI Native 0.1.1** includes the **0.5.6** service. The server updater cannot replace the SwiftUI app.

To update, save drafts, quit **ExUI Native**, keep a backup of the previous app and [install the new DMG](../macos/README.md#install-the-dmg). Reopen a saved chat to check its history. If the new app fails, quit it and restore the previous copy. This replaces just the app bundle. Leave the shared data directory and **ExUI.app** in place.

## Using the Rust updater

On the Mac, open **Control Center → Advanced → ExUI updates**. The switch controls both periodic checks and automatic installation. **Check for updates** fetches the signed manifest once. With automatic updates off, it leaves the current app in place. Enabling the switch starts a fresh check. Only a local signed-in device can access these controls.

ExUI checks when the server starts, once an hour and within a few seconds of changes to the local manifest. Keep the Mac awake and ExUI running for background checks. When a newer version is ready, close running terminals and let chats, approvals, queued messages, device pairing and jobs finish. After ten idle seconds ExUI checks for background tools and subagents, blocks new writes during handoff and restarts on the same port. A stale window offers **Reload**. Existing idle chat processes end and their saved threads remain available to resume.

## Publishing locally

The release channel is private to this Mac. Only a publisher with the matching Ed25519 key can create an accepted release. The signing key is outside the project in the owner's private configuration directory. Protect it like any other release credential. Back it up securely and never add it to the app, source tree or feed. The raw public verification key is compiled from `crates/cui-server/src/updates/release.pub`. A new trust root requires an independently verified launcher replacement.

1. Review and test the change. Use a stable, increasing three-part workspace version in `Cargo.toml`. Run Cargo to refresh the lockfile. A release version is immutable.
2. Run `make publish-local` from the project. It exports the site, builds in a separate publisher target, verifies the local code signature, signs the manifest and places the binary before the new manifest. This action makes the release eligible for installation immediately.
3. Check the running version in Advanced or with `./target/release/exui status`. The Finder launcher and its `--version` remain at the bootstrap version. The selected server contains the whole running app, including its web UI.

The default folder is `~/Library/Application Support/ExUI/updates/feed`, or `$EXUI_DATA_DIR/updates/feed` for an isolated profile. The publisher writes a versioned executable and `latest.json`. No GitHub repo or public release channel is configured. If the owner hosts these files later, set `EXUI_UPDATE_URL` to the public HTTPS directory in the server launch environment. Serve one platform per directory, the executable first and manifest last. The client rejects redirects, embedded credentials, private addresses, mismatched targets, bad signatures, wrong sizes and SHA-256 mismatches. The same key is required for both channels.

## Recovery

The launcher verifies managed files again at launch. An intentional exit during startup leaves an accepted version in place. If a trial was still pending, ExUI restores the previous database and leaves the new version eligible for another attempt. An interrupted trial without a clean shutdown is recovered before normal or development startup can open the database. A snapshot failure before the candidate starts is retryable. A release that failed its own checks remains blocked across launcher replacement and later intermediate upgrades.

The launcher keeps versions under `updates/versions`. It takes a private SQLite snapshot of `app.db` after the old server has shut down. During a trial the new server cannot accept writes until repeated checks confirm its process, port, version, health response and embedded site. Failed trials restore the snapshot and restart the previous release. Once accepted, the running server uses the existing shared data. A later startup failure can fall back to the previous executable. Release authors should keep database changes backward compatible. Automatic recovery covers failed startup checks, not defects found during later use.

For a local replacement, close sessions and terminals and finish installations and sign-ins first. The Finder restart script and the login item check for idle work under the server’s write lock. If an older worker cannot perform that check, finish work and stop the old version manually. Login items use the default profile. Opening during shutdown waits for a consistent control socket and HTTP health response.

If a release is skipped, publish the fix under a higher version. If the app cannot open, inspect `~/Library/Logs/ExUI/background.log` and use the known-good launcher. Preserve `app.db`, any SQLite sidecars, the recovery snapshot and `updates/install.json` until recovery is complete. The updater never replaces Codex, its credentials or its transcript directory.

Run `make test-updates` to exercise both real release versions, signed failure and rollback with disposable keys, temporary data and a loopback port. The test needs cached Cargo dependencies and the Mac build tools.
