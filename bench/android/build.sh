#!/bin/sh
# Usage: sh bench/android/build.sh [x86_64-linux-android|aarch64-linux-android]
set -eu
cd "$(dirname "$0")"
abi=${1:-x86_64-linux-android}
case "$abi" in x86_64-linux-android|aarch64-linux-android) ;; *) echo 'Unsupported ABI' >&2; exit 2 ;; esac
: "${ANDROID_HOME:?set ANDROID_HOME}" "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"
# cargo-apk scans these even if Cargo keeps intermediates outside target/.
mkdir -p "target/$abi/debug/build" "target/$abi/debug/deps" "target/lab/$abi"
for backend in software gl vulkan; do
    set -- --lib --target "$abi"
    if [ "$backend" != software ]; then set -- "$@" --features "$backend"; fi
    cargo apk build "$@"
    cp target/debug/apk/motion-lab.apk "target/lab/$abi/$backend.apk"
done
