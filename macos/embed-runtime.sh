#!/bin/bash
set -euo pipefail
app=$1
lib="$app/Contents/Frameworks"
bin="$app/Contents/MacOS"
resources="$app/Contents/Resources"
mkdir -p "$lib"
usb=$(brew --prefix libusb)
ssl=$(brew --prefix "${OPENSSL_FORMULA:-openssl}")

cp -L "$usb/lib/libusb-1.0.dylib" "$ssl/lib/libssl.dylib" "$ssl/lib/libcrypto.dylib" "$lib/"
cp "$ssl/bin/openssl" "$bin/"
cp "$usb/COPYING" "$resources/libusb-LICENSE.txt"
cp "$ssl/LICENSE.txt" "$resources/OpenSSL-LICENSE.txt"
# The package cache only contains the library subdirectory, so keep this license
# copy in sync with the pinned adb.client revision.
script_dir=$(cd "$(dirname "$0")" && pwd)
cp "$script_dir/adb-client-LICENSE.txt" "$resources/adb-client-LICENSE.txt"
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
