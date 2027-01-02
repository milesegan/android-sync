# Android Sync in Blood

Android Sync mirrors one Mac folder to an Android phone over USB. The
Blood app requires Apple silicon and macOS 15 or later.

<p align="center">
  <img src="docs/screenshot.png" width="490" alt="Android Sync showing sample Audiobooks folders on a Mac and phone, with controls for deleting extra files and previewing changes">
</p>

Download the DMG from [GitHub Releases](https://github.com/milesegan/android-sync/releases)
and drag Android Sync to Applications. Blood release builds bundle libusb
and OpenSSL. The original Tauri app is documented in the
[1.3.1 README](https://github.com/milesegan/android-sync/blob/v1.3.1/README.md).
When switching from Tauri, set both paths again and preview before syncing.

## Build and run the Blood app

Use an Apple silicon Mac with macOS 15 or later, the Xcode command line
tools, [Blood 0.0.30](https://github.com/anomalyco/blood), libusb, and
OpenSSL. Install the Homebrew dependencies **before** compiling so the ADB
library detects the libusb headers.

```sh
brew install libusb openssl
blood pkg fetch
blood test
blood check app
blood lint app
./bundle.sh
open "build/Android Sync.app"
```

For a faster development build, use `./bundle.sh --dev`. The bundle is
ad hoc signed for local use and loads the Homebrew libraries at runtime.
The app uses a dark window and has no automatic updater.

## Sync a folder

1. Enable USB debugging on your phone, connect it by USB, and unlock it.
2. Choose a Mac folder and enter a dedicated destination such as
   `/sdcard/AndroidSync`. The app remembers both folders and the deletion
   setting. Preview mode resets on launch.
3. Turn on **Preview only** and click **Preview sync**. Allow debugging on
   the phone if prompted. If an ADB server owns the interface, the retry
   button stops that server. This disconnects its other clients.
4. Check the counts before turning off preview and starting a sync.
   **Delete extra files** defaults to on. It removes extra visible files in
   the destination after successful copying and media publication. Turn it
   off to keep unrelated files. Hidden entries and skipped local symlinks
   are protected. The app refuses to prune storage roots.

The phone must support Android's `find -printf`. Invalid listings, ambiguous
case-insensitive filenames and file/directory conflicts stop the sync.
Cancel stops the worker process. Files already transferred stay on the phone.

## Implementation

- [Window](app/window.blood) and [Design](app/design.blood) use Blood's
  `ui.app`, `ui`, and `motion` for the fields, switches, progress, and sync
  controls.
- [Planning](app/plan.blood) compares size and modification time with a
  one-second tolerance. Preview and sync share the same plan.
- [Transfers](app/transfer.blood) import
  [blood-adb-client](https://github.com/milesegan/blood-adb-client) directly.
  One USB multiplexer carries shell commands and streaming sync frames.
  No ADB CLI is required. The client uses OpenSSL for authentication.
- [The protocol](app/protocol.blood) defines typed JSON-line worker events and
  the progress service. [Errors](app/error.blood) classify ADB and I/O failures
  once at the worker boundary.
- [The macOS bridge](macos/bridge.m) wraps the system folder picker and
  launches the same Blood executable as a cancellable worker. The app reuses
  existing ADB keys and stores its settings under
  `~/Library/Application Support/com.miles.android-sync`.
- `blood test` runs unit tests, property checks for path normalization, quoting
  and planning, a simulated-host settings test, and an exhaustive model of the
  window's sync lifecycle.

## Publishing a release

The [release workflow](.github/workflows/release.yaml) tests, builds and
packages a standalone Apple silicon DMG on pushes to main and manual runs
with a blank `promote_tag`.
These test builds are ad hoc signed and kept as Actions artifacts for seven
days. They do not publish a GitHub release.

Push a new numeric version tag such as `v2.0.0` on the desired main commit to
publish. The tag supplies the app version. GitHub Actions signs the nested
binaries, app and disk image with Developer ID, submits the DMG to Apple,
staples and validates the notarization ticket, then publishes the DMG and
its SHA-256 checksum to GitHub Releases. The bundled app includes the libusb,
OpenSSL, and blood-adb-client license texts in its Resources folder.

If Apple silicon runners are unavailable, run the workflow on main with
`promote_tag` set to the existing version tag. An Intel Mac runner signs and
publishes the Apple silicon app from a successful main push at the exact
tagged commit. This requires the original build artifact to still be available.

The workflow uses the repository secrets `APPLE_CERTIFICATE` (base64-encoded
Developer ID Application .p12), `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD` (app-specific) and
`APPLE_TEAM_ID`. Only the publish job receives repository write permission.
