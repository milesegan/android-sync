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
resources="$app/Contents/Resources"
usb=$(brew --prefix libusb)
ssl=$(brew --prefix "${OPENSSL_FORMULA:-openssl}")

ditto "build/Android Sync.app" "$app"
mkdir -p "$lib"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"
cp -L "$usb/lib/libusb-1.0.dylib" "$ssl/lib/libssl.dylib" "$ssl/lib/libcrypto.dylib" "$lib/"
cp "$ssl/bin/openssl" "$bin/"
cp "$usb/COPYING" "$resources/libusb-LICENSE.txt"
cp "$ssl/LICENSE.txt" "$resources/OpenSSL-LICENSE.txt"
cp .blood/pkgs/*/blood/../LICENSE "$resources/adb-client-LICENSE.txt"
chmod u+w "$lib/"*.dylib "$bin/openssl"

# Homebrew bottles link to absolute Cellar paths. Use paths relative to
# each loader, including the separate openssl process used for ADB auth.
for file in "$lib/"*.dylib; do
    install_name_tool -id "@loader_path/$(basename "$file")" "$file"
done
for file in "$lib/libssl.dylib" "$bin/openssl"; do
    otool -L "$file" | awk 'NR > 1 { print $1 }' | while read -r dep; do
        case "$dep" in
            /*/libcrypto.*dylib) name=libcrypto.dylib ;;
            /*/libssl.*dylib) name=libssl.dylib ;;
            *) continue ;;
        esac
        install_name_tool -change "$dep" "@loader_path/../Frameworks/$name" "$file"
    done
done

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
OPENSSL_CONF=/dev/null "$bin/openssl" version

ln -s /Applications "$stage/Applications"
dmg="build/Android-Sync-$version-arm64.dmg"
hdiutil create -ov -volname "Android Sync" -srcfolder "$stage" -format UDZO "$dmg"
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
    codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$dmg"
fi
hdiutil verify "$dmg"
