#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ ! -f /opt/homebrew/include/libusb-1.0/libusb.h ] && [ ! -f /usr/local/include/libusb-1.0/libusb.h ]; then
    echo "Install libusb with brew install libusb before building." >&2
    exit 1
fi
app="build/Android Sync.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp macos/Info.plist "$app/Contents/"
cp macos/icon.icns "$app/Contents/Resources/"
ANDROID_SYNC_CC="${BLOOD_CC:-clang}" BLOOD_CC="$PWD/macos/compile.sh" blood build "$@" -o "$app/Contents/MacOS/android-sync"
codesign --force --sign - "$app"
