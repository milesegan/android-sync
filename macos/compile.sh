#!/bin/sh
# Blood applies each package's C flags separately. Raise the native UI
# queue limit for bursts of path input without editing the pinned dependency.
set -eu
for arg do
    case "$arg" in
        */mac/shell_mac.m) set -- -DUI_IME_COMMIT_MAX=128 "$@"; break ;;
    esac
done
exec "${ANDROID_SYNC_CC:-clang}" "$@"
