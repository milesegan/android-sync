#!/bin/bash
# Stage the release separately so a later development build can't inherit
# stale libraries, signatures or version numbers.
set -euo pipefail
cd "$(dirname "$0")/.."
version=${1:?expected a numeric release version}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
stage=$(mktemp -d "$PWD/build/stage.XXXXXXXX")
app="$stage/Android Sync.app"
lib="$app/Contents/Frameworks"
bin="$app/Contents/MacOS"
ditto "build/Android Sync.app" "$app"
if [[ -z "${PROMOTE_TAG:-}" ]]; then
    ./macos/embed-runtime.sh "$app"
fi
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"

sign=(-f -s -)
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
    sign=(-f -s "$APPLE_SIGNING_IDENTITY" --options runtime --timestamp)
fi
for file in "$lib/"*.dylib "$bin/openssl" "$bin/android-sync"; do
    lipo "$file" -verify_arch arm64
    if otool -L "$file" | tail -n +2 | grep -E '/opt/homebrew/|/usr/local/'; then
        echo "Unbundled dependency in $file" >&2
        exit 1
    fi
    if [[ "${GITHUB_ACTIONS:-}" == true ]]; then
        vtool -show-build "$file" | awk '$1 == "minos" && $2 + 0 > 15 { print "Requires newer macOS:", $2; exit 1 }'
    fi
    codesign "${sign[@]}" "$file"
done
codesign "${sign[@]}" "$app"
codesign --verify --deep --strict "$app"
if [[ $(uname -m) == arm64 ]]; then OPENSSL_CONF=/dev/null "$bin/openssl" version; fi

ln -s /Applications "$stage/Applications"
dmg="build/Android-Sync-$version-arm64.dmg"
hdiutil create -ov -volname "Android Sync" -srcfolder "$stage" -format UDZO "$dmg"
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
    codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$dmg"
fi
hdiutil verify "$dmg"
