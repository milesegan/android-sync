# Android Sync in Blood

This branch builds a native Mac app in Blood. It mirrors one Mac folder to
one Android phone over USB. The Blood project lives at the repository root.
The original Tauri sources and release workflow remain for reference.

## Build and run the Blood app

Use an Apple silicon Mac with macOS 15 or later, the Xcode command line
tools, [Blood 0.0.19](https://github.com/anomalyco/blood), libusb, and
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
This build uses a dark window and has no automatic updater. The signed
downloads and release instructions further down apply to the Tauri app.

Use the scoped check and lint commands above with Blood 0.0.19. Unscoped
checks also validate the upstream ADB command-line entry point, which
provides `std.sys.Host` outside this package's program root. The app
doesn't call that entry point.

## Sync a folder

1. Enable USB debugging on your phone, connect it by USB, and unlock it.
2. Choose a Mac folder and enter a dedicated destination such as
   `/sdcard/AndroidSync`. The app remembers both folders and the deletion
   setting. If Blood has no settings file yet, it imports a single complete
   folder pair and deletion preference from the original Mac app’s WebKit
   storage, when available. This only saves preferences. It never starts a
   sync. Preview mode resets on launch.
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

- [Window](app/window.blood) uses Blood's `ui.app` and `ui.kit` for the
  fields, switches, progress, and sync controls.
- [Planning](app/plan.blood) compares size and modification time with a
  one-second tolerance. Preview and sync share the same plan.
- [Transfers](app/transfer.blood) import
  [blood-adb-client](https://github.com/milesegan/blood-adb-client) directly.
  One USB multiplexer carries shell commands and streaming sync frames.
  No ADB CLI is required. The client uses OpenSSL for authentication.
- [The macOS bridge](macos/bridge.m) wraps the system folder picker and
  launches the same Blood executable as a cancellable worker. Progress
  travels over a pipe. The app reuses existing ADB keys and stores its
  settings under `~/Library/Application Support/com.miles.android-sync`.

---

# Original Tauri app

A small Mac app that copies a folder from your Mac to an Android phone over USB.

<p align="center">
  <img src="docs/screenshot.png" alt="The Android Sync window: a folder on the Mac, a folder on the phone, Delete extra files and Preview only switches, and a Start sync button" width="552">
</p>

Pick a folder on your Mac, type the folder on the phone it should mirror it
to, and press **Start sync**. Android Sync talks to the phone directly over USB using
the ADB protocol, so you don't need Android File Transfer, MTP, or a separate
`adb` install.

## Download

Get the latest `.dmg` from the
[releases page](https://github.com/milesegan/android-sync/releases/latest),
open it, and drag **Android Sync** to Applications. It's signed and notarized,
and runs on Apple silicon and Intel Macs.

Android Sync needs **macOS 11 Big Sur or later**. On Big Sur and Monterey,
install the latest Safari update too (Safari 16.4 or newer), because the app's
window is drawn by the system's built-in WebKit.

## What a sync does

- **Copies one way, Mac → phone.** A file is copied when it is missing on the
  phone, or its size or modification time differs from the Mac copy. Copied
  files keep the Mac file's modification time. Everything else is left alone,
  so running it again only copies what changed.
- **Deletes extra files on the phone** (on by default). After copying, files
  and folders inside the phone folder that aren't on the Mac are removed, so
  the phone folder matches the Mac folder. Turn off **Delete extra files** to
  only add and update files.
- **Creates folders** on the phone to match the folder structure on the Mac.
- **Skips dotfiles** such as `.DS_Store`, and anything that isn't a regular
  file or folder (symlinks, for example).
- **Preview only** runs the same check without copying or deleting, and
  reports how many files a real sync would copy and delete, and how many bytes
  it would transfer.
- **Cancel** stops a sync at any point, including while waiting for the phone
  to approve the connection. The file being copied when you cancel is removed
  by the phone, and the next sync copies it again.

> [!WARNING]
> With **Delete extra files** on, anything in the phone folder that isn't in
> the Mac folder is deleted, including files other apps saved there. Use a
> folder that only Android Sync writes to, and run **Preview only** first if
> you're unsure. A few things are always kept:
>
> - Hidden files and folders on the phone, such as `.nomedia` and
>   `.thumbnails`.
> - Anything matching a dotfile, symlink or other entry that was skipped on
>   the Mac.
> - Names are compared without case, so `Song.mp3` on the Mac keeps
>   `song.mp3` on the phone.
>
> Deleting is refused for the top of shared storage and similar folders
> (`/`, `/sdcard`, `/storage/emulated/0`, `/sdcard/Android` and other
> top-level folders), where it would remove other apps' files.

> [!NOTE]
> Version 1.0.0 and earlier didn't keep modification times, so files they copied
> are dated 1970 on the phone. The next sync copies those files again once,
> with the right dates.

## Using it

1. On the phone, turn on **Developer options** and then **USB debugging**
   (Settings → About phone → tap *Build number* seven times, then
   Settings → System → Developer options).
2. Connect the phone with a USB cable and unlock it.
3. In Android Sync, choose the folder on your Mac and enter the destination on
   the phone, for example `/sdcard/Music`. Both are remembered for next time.
4. Press **Start sync**. The first time, the phone asks *“Allow USB
   debugging?”*. Tap **Allow** (tick *Always allow from this computer* to skip
   the prompt in future).

The window follows your Mac's light or dark appearance.

### USB debugging key

The phone remembers which computers it trusts by their ADB key. Android Sync
uses your existing key at `~/.android/adbkey` (or under `$ANDROID_USER_HOME`)
if you have one, so a phone that already trusts your `adb` doesn't ask again.
Otherwise it creates its own key in the app's data folder and keeps reusing it.

## Troubleshooting

| Message | What to do |
| --- | --- |
| *No Android device detected over USB* | Check the cable, unlock the phone, and make sure USB debugging is on. Some cables only charge. |
| *Multiple Android devices detected* | Unplug all but one phone. |
| *Android is waiting for USB debugging approval* or *Android did not respond* | Unlock the phone and tap **Allow** on the prompt. If no prompt appears, reconnect the cable and try again. |
| *Deleting extra files isn't allowed in …* | The phone folder is the top of shared storage or another system folder. Choose a folder inside it, for example `/sdcard/Music`, or turn off **Delete extra files**. |
| *USB connection busy* / *Another app is using the Android USB debugging connection* | Only one program can use the phone's debugging connection at a time. When an existing `adb` process is running, press **Kill adb and sync** to stop it automatically; otherwise quit Android Studio, scrcpy and similar tools. |

## Building from source

You need:

- [Rust](https://rustup.rs) 1.88 or newer
- [Node.js](https://nodejs.org) and [pnpm](https://pnpm.io)
- The [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your
  platform (on macOS, the Xcode Command Line Tools)

Then:

```bash
pnpm install
```

```bash
pnpm tauri dev
```

To build a release app bundle (written to `src-tauri/target/release/bundle/`):

```bash
pnpm tauri build
```

Run the Rust tests with:

```bash
cargo test --manifest-path src-tauri/Cargo.toml
```

The app is developed and tested on macOS.

### Releasing

Set the same `version` in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`
and `package.json`, commit, then tag the commit with that version and push the
tag, for example:

```bash
git tag v0.2.0
```

```bash
git push origin main v0.2.0
```

Only tags of the form `v1.2.3` start a release, and the workflow stops if the
tag doesn't match the version in all three files. The
[release workflow](.github/workflows/release.yaml) runs the tests, builds a
universal app, signs and notarizes it, attaches signed updater artifacts and
`latest.json`, and publishes a GitHub release for the tag with the `.dmg`
attached. It needs these repository secrets: `APPLE_CERTIFICATE` (the Developer
ID Application certificate as a base64 `.p12`), `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD` (an app-specific
password), `APPLE_TEAM_ID`, and `TAURI_SIGNING_PRIVATE_KEY` (the Tauri updater
signing key matching `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`).

## How it's put together

Android Sync is a [Tauri 2](https://tauri.app) app with a React + TypeScript
front end.

| Path | What's there |
| --- | --- |
| `src/App.tsx`, `src/App.css` | The whole user interface |
| `src-tauri/src/lib.rs` | The sync: scanning the folder, connecting over USB, comparing against the phone, copying and deleting files |
| `src-tauri/src/adb_key.rs` | Finding or creating the USB debugging key |
| `src-tauri/vendor/adb_client` | A patched copy of the [`adb_client`](https://github.com/cocool97/adb_client) crate with finite handshake timeouts, file mtime forwarding, and upload status checking (see its `PATCH.md`) |

A sync scans the Mac folder, connects to the phone, creates any missing
folders, lists the files and folders already on the phone with `find`, pushes
each new or changed file along with its modification time, and then removes extra files with `rm` and empty
extra folders with `rmdir`. Progress is sent to the
window as `sync-progress` events.
